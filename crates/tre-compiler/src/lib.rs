//! # tre-compiler
//!
//! Oxc-powered TSX/TS analyzer and `$()` boundary compiler for Tre Framework.
//!
//! Capabilities:
//! 1. Parses `.ts`/`.tsx` modules with `oxc_parser` + `oxc_semantic`.
//! 2. Discovers `$()` boundaries (`component$`, `onClick$`, `useTask$`, `routeLoader$`,
//!    `routeAction$`, `server$`, `useLiveSignal$`, `wasm$`).
//! 3. Runs **Static Capture & Serializability Verification** at compile time:
//!    - `TRE-Q0101`: Rejects server-only symbols (`db`, `process.env`, `routeLoader$`, etc.) leaked into client QRLs.
//!    - `TRE-Q0102`: Rejects non-serializable captures (raw functions, `Promise`, `WeakMap`, class instances).
//!    - `TRE-Q0103`: Automatically narrows object captures (e.g., `user` -> `user.id`) when only static fields are read.
//! 4. Emits split client QRL ESM chunks + server metadata for `tre-bundler` and `tre-ssr`.

pub mod aot;
pub mod icons;
pub mod loader_plan;
pub mod transpile;
mod views;

use std::collections::{BTreeMap, BTreeSet};

use oxc_allocator::Allocator;
use oxc_ast::ast::{
    ArrowFunctionBody, BindingPattern, Declaration, ExportDefaultDeclarationKind, Expression,
    ImportDeclarationSpecifier, JSXAttributeName, JSXAttributeValue, JSXExpression,
    ObjectPropertyKind, PropertyKey, Statement, VariableDeclarationKind, VariableDeclarator,
};
use oxc_ast::AstKind;
use oxc_parser::Parser;
use oxc_semantic::{Semantic, SemanticBuilder, SymbolId};
use oxc_span::{GetSpan, SourceType, Span};
use serde::{Deserialize, Serialize};
use tre_core::{AotComponent, QrlId, TreCode, TreError};

pub use aot::emit_rust_ssr_fn;
pub use transpile::{transpile_minified_ts_to_esm, transpile_ts_to_esm};

pub const TRE_LIVE: &str = "@tre/live";
pub const TRE_LIVE_MODULE: &str = "/@tre/live/region.view.tsx";
pub const TRE_HEADLESS: &str = "@tre/headless";
pub const TRE_HEADLESS_MODULE: &str = "/@tre/headless/primitives.view.tsx";
pub const TRE_ICONS: &str = "@tre/icons";
pub const TRE_ICONS_MODULE: &str = "/@tre/icons/icon.view.tsx";
pub const TRE_MOTION: &str = "@tre/motion";
pub const TRE_MOTION_CSS: &str = "@tre/motion/motion.css";
pub const TRE_UI: &str = "@tre/ui";
pub const TRE_UI_VIEW: &str = "@tre/ui/ui.view.tsx";

/// Category of `$()` boundary discovered by the compiler.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BoundaryKind {
    Component,
    ClientQrl,
    ServerLoader,
    ServerAction,
    ServerRpc,
    LiveSignal,
    WasmQrl,
}

impl BoundaryKind {
    pub fn from_callee_name(name: &str) -> Option<Self> {
        match name {
            "component$" => Some(Self::Component),
            "routeLoader$" => Some(Self::ServerLoader),
            "routeAction$" => Some(Self::ServerAction),
            "server$" => Some(Self::ServerRpc),
            "useLiveSignal$" => Some(Self::LiveSignal),
            "wasm$" => Some(Self::WasmQrl),
            "$" | "useTask$" | "useVisibleTask$" => Some(Self::ClientQrl),
            n if n.starts_with("on") && n.ends_with('$') && n.len() > 3 => Some(Self::ClientQrl),
            _ => None,
        }
    }

    pub fn is_client_executable(self) -> bool {
        matches!(self, Self::Component | Self::ClientQrl | Self::WasmQrl)
    }
}

/// A compiled lazy-loadable QRL chunk emitted by `tre-compiler`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledQrl {
    pub id: QrlId,
    pub symbol: String,
    pub kind: BoundaryKind,
    pub captures: Vec<String>,
    pub narrowed_from: Vec<String>,
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_map: Option<String>,
    pub is_wasm: bool,
}

/// Compiler diagnostic notice (e.g. `TRE-Q0103` capture narrowing).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompilerNotice {
    pub code: TreCode,
    pub message: String,
    pub location: String,
}

/// Metadata & optional QuickJS handler for a route-scoped `export const mcp = tool(...)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledMcpTool {
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub handler_js: Option<String>,
    #[serde(default)]
    pub input_schema: Option<serde_json::Value>,
}

/// Full output of compiling a single `.ts` / `.tsx` source module.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompileOutput {
    pub module_path: String,
    pub qrl_chunks: Vec<CompiledQrl>,
    pub aot_components: Vec<AotComponent>,
    pub server_exports: Vec<String>,
    pub live_topics: Vec<String>,
    pub has_loader: bool,
    pub has_action: bool,
    #[serde(skip)]
    pub dev_handler_offsets: BTreeMap<&'static str, u32>,
    #[serde(default)]
    pub js_loader: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<tre_core::manifest::SessionPolicy>,
    #[serde(default)]
    pub js_action: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub js_stream_loaders: BTreeMap<String, String>,
    #[serde(default)]
    pub mcp_tools: Vec<CompiledMcpTool>,
    #[serde(default)]
    pub css_imports: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub view_css_imports: Vec<(String, String)>,
    #[serde(default)]
    pub stylesheets: Vec<String>,
    pub notices: Vec<CompilerNotice>,
    pub server_stub: String,
    pub rust_ssr_code: String,
}

/// Compiles a Tre `.ts`/`.tsx` module, returning hard compile errors (`TRE-Q0101`, `TRE-Q0102`, `TRE-Q0104`)
/// or the split client QRL chunks + server stub.
pub fn compile_module(module_path: &str, source_text: &str) -> Result<CompileOutput, Vec<TreError>> {
    compile_module_with_views(module_path, source_text, |_, specifier| {
        Err(format!("view import `{specifier}` requires a project resolver"))
    })
}

/// Compiles a route with a resolver for local view modules. The resolver returns a
/// stable project-relative path and the source text.
pub fn compile_module_with_views(
    module_path: &str,
    source_text: &str,
    load_view: impl Fn(&str, &str) -> Result<(String, String), String>,
) -> Result<CompileOutput, Vec<TreError>> {
    compile_module_with_source_maps(module_path, source_text, load_view, false)
}

pub fn compile_module_with_source_maps(
    module_path: &str,
    source_text: &str,
    load_view: impl Fn(&str, &str) -> Result<(String, String), String>,
    source_maps: bool,
) -> Result<CompileOutput, Vec<TreError>> {
    let allocator = Allocator::default();
    let source_type = SourceType::from_path(module_path).unwrap_or_else(|_| SourceType::tsx());

    let parsed = Parser::new(&allocator, source_text, source_type).parse();
    if parsed.fatal_error || !parsed.diagnostics.is_empty() {
        let errs = parsed
            .diagnostics
            .into_iter()
            .map(|d| parser_diagnostic(module_path, source_text, &d.message, &d.labels))
            .collect::<Vec<_>>();
        return Err(if errs.is_empty() {
            vec![TreError::from_code(TreCode::Q0104, "fatal parse error").with_location(module_path)]
        } else {
            errs
        });
    }

    let program = parsed.program;
    let css_imports = collect_css_imports(&program, module_path, source_text).map_err(|err| vec![err])?;
    let views = views::link(&allocator, &program, module_path, source_text, &load_view)
        .map_err(|err| vec![err])?;
    let sem_ret = SemanticBuilder::new_compiler()
        .with_build_nodes(true)
        .build(&program);
    let semantic = &sem_ret.semantic;

    // Collect top-level server-only imports and variable kinds for static verification.
    let server_symbols = collect_server_symbols(&program, semantic);
    let non_serializable = collect_non_serializable_symbols(&program, semantic);
    let signal_symbols = collect_signal_symbols(semantic);
    let local_components = collect_local_components(semantic);
    validate_view_bindings(semantic, &views.imports, module_path, source_text)
        .map_err(|err| vec![err])?;

    let mut errors = Vec::new();
    let mut notices = Vec::new();
    let mut qrl_chunks = Vec::new();
    let mut server_exports = Vec::new();
    let mut live_topics = Vec::new();
    let mut has_loader = false;
    let mut has_action = false;
    let mut js_loader = None;
    let mut session = None;
    let mut js_action = None;
    let mut dev_handler_offsets = BTreeMap::new();
    let mut js_stream_loaders = BTreeMap::new();
    let mut mcp_tools: Vec<CompiledMcpTool> = Vec::new();
    let mut qrl_counter: usize = 0;

    let mut qrl_by_span_start: BTreeMap<u32, (QrlId, Vec<String>)> = BTreeMap::new();
    let mut component_spans: Vec<(String, QrlId, Span)> = Vec::new();
    let mut signal_declarations = Vec::new();
    let mut live_var_topics: BTreeMap<String, String> = BTreeMap::new();
    let mut live_var_defaults: BTreeMap<String, String> = BTreeMap::new();

    for node in semantic.nodes().iter() {
        if let AstKind::VariableDeclarator(var) = node.kind() {
            if let Some(sym) = binding_symbol_id(var, semantic) {
                let name = semantic.scoping().symbol_name(sym).to_string();
                if let Some(Expression::CallExpression(call)) = &var.init {
                    if let Some(callee) = call_callee_name(&call.callee) {
                        if matches!(callee, "useSignal" | "useStore" | "signal") {
                            let initial = match call.arguments.first().and_then(|a| a.as_expression()) {
                                    Some(Expression::NumericLiteral(n)) => {
                                        if n.value.fract() == 0.0 && n.value.abs() <= 9_007_199_254_740_991.0 {
                                            Some(tre_core::SnapshotValue::I64(n.value as i64))
                                        } else {
                                            Some(tre_core::SnapshotValue::F64(n.value))
                                        }
                                    }
                                    Some(Expression::BooleanLiteral(b)) => Some(tre_core::SnapshotValue::Bool(b.value)),
                                    Some(Expression::StringLiteral(s)) => s.value.as_str().map(|s| tre_core::SnapshotValue::String(s.to_string())),
                                    Some(Expression::NullLiteral(_)) => Some(tre_core::SnapshotValue::Null),
                                    _ => None,
                            };
                            signal_declarations.push((var.span, name, initial));
                        } else if matches!(callee, "useLiveSignal$" | "live") {
                            if let Some(first) = call.arguments.first().and_then(|a| a.as_expression()) {
                                if let Expression::StringLiteral(lit) = first {
                                    if let Some(topic) = lit.value.as_str() {
                                        live_var_topics.insert(name, topic.to_string());
                                        if !live_topics.iter().any(|t| t == topic) {
                                            live_topics.push(topic.to_string());
                                        }
                                        if let Some(Expression::StringLiteral(def)) = call.arguments.get(1).and_then(|a| a.as_expression()) {
                                            if let Some(d) = def.value.as_str() {
                                                live_var_defaults.insert(topic.to_string(), d.to_string());
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // Scan top-level Gióng-First route verb exports and deferred loaders.
    for stmt in &program.body {
        let Statement::ExportDeclaration(exp) = stmt else {
            continue;
        };
        let mut record_verb = |name: &str, offset: u32, extract: &dyn Fn() -> Option<String>| {
            if name == "get" {
                has_loader = true;
                server_exports.push("get".to_string());
                if js_loader.is_none() {
                    js_loader = extract();
                    if source_maps && js_loader.is_some() {
                        dev_handler_offsets.insert("GET", offset);
                    }
                }
            } else if matches!(name, "post" | "put" | "del" | "patch") {
                has_action = true;
                server_exports.push(name.to_string());
                if js_action.is_none() {
                    js_action = extract();
                    if source_maps && js_action.is_some() {
                        // The route router serves the selected form handler via POST.
                        dev_handler_offsets.insert("POST", offset);
                    }
                }
            }
        };
        match &exp.declaration {
            Declaration::FunctionDeclaration(f) => {
                if let Some(id) = &f.id {
                    if id.name == "session" {
                        errors.push(session_export_error(module_path));
                    } else if id.name == "stream" {
                        errors.push(deferred_error(module_path, "export `stream` as an object of named loaders"));
                    } else {
                        record_verb(id.name.as_str(), id.span.start, &|| extract_js_handler_from_fn(f, source_text));
                    }
                }
            }
            Declaration::VariableDeclaration(vars) => {
                for var in &vars.declarations {
                    let Some(sym) = binding_symbol_id(var, semantic) else { continue };
                    let name = semantic.scoping().symbol_name(sym);
                    if name == "session" {
                        use tre_core::manifest::SessionPolicy;
                        session = match (&var.init, vars.kind) {
                            (Some(Expression::StringLiteral(value)), VariableDeclarationKind::Const) => match value.value.as_str() {
                                Some("login") => Some(SessionPolicy::Login),
                                Some("required") => Some(SessionPolicy::Required),
                                Some("logout") => Some(SessionPolicy::Logout),
                                _ => None,
                            },
                            _ => None,
                        };
                        if session.is_none() {
                            errors.push(session_export_error(module_path));
                        }
                        continue;
                    }
                    let Some(init) = &var.init else { continue };
                    if name == "stream" {
                        match extract_stream_loaders(init, source_text, module_path) {
                            Ok(loaders) => js_stream_loaders = loaders,
                            Err(error) => errors.push(error),
                        }
                        continue;
                    }
                    let extracted = collect_mcp_tools_from_expr(init, source_text);
                    if !extracted.is_empty() {
                        mcp_tools.extend(extracted);
                    } else if name != "mcp" {
                        record_verb(name, var.id.span().start, &|| extract_js_handler_from_expr(init, source_text));
                    }
                }
            }
            _ => {}
        }
    }

    // Scan AST nodes for `$()` CallExpressions, JSX `on*$` / `on:*` attributes, and `export default` components.
    for node in semantic.nodes().iter() {
        let (callee_name, kind, fn_span) = match node.kind() {
            AstKind::ExportDefaultDeclaration(def) => {
                let (name, span) = match &def.declaration {
                    ExportDefaultDeclarationKind::FunctionDeclaration(f) => {
                        let n = f.id.as_ref().map(|id| id.name.as_str()).unwrap_or("Page");
                        (n, f.span)
                    }
                    ExportDefaultDeclarationKind::ArrowFunctionExpression(f) => ("Page", f.span),
                    ExportDefaultDeclarationKind::FunctionExpression(f) => {
                        let n = f.id.as_ref().map(|id| id.name.as_str()).unwrap_or("Page");
                        (n, f.span)
                    }
                    _ => continue,
                };
                if component_spans.iter().any(|(_, _, s)| *s == span) {
                    continue;
                }
                (name, BoundaryKind::Component, span)
            }
            AstKind::CallExpression(call) => {
                let Some(name) = call_callee_name(&call.callee) else {
                    continue;
                };
                let Some(kind) = BoundaryKind::from_callee_name(name) else {
                    continue;
                };
                match kind {
                    BoundaryKind::ServerLoader => {
                        has_loader = true;
                        server_exports.push(format!("loader_{}", server_exports.len()));
                        if js_loader.is_none() {
                            js_loader = extract_non_stub_js_handler(call, source_text);
                        }
                        continue;
                    }
                    BoundaryKind::ServerAction => {
                        has_action = true;
                        server_exports.push(format!("action_{}", server_exports.len()));
                        if js_action.is_none() {
                            js_action = extract_non_stub_js_handler(call, source_text);
                        }
                        continue;
                    }
                    BoundaryKind::ServerRpc => {
                        server_exports.push(format!("rpc_{}", server_exports.len()));
                        continue;
                    }
                    BoundaryKind::LiveSignal => {
                        if let Some(first) = call.arguments.first() {
                            if let Some(expr) = first.as_expression() {
                                if let Expression::StringLiteral(lit) = expr {
                                    if let Some(topic) = lit.value.as_str() {
                                        if !live_topics.iter().any(|t| t == topic) {
                                            live_topics.push(topic.to_string());
                                        }
                                    }
                                }
                            }
                        }
                        continue;
                    }
                    _ => {}
                }
                let Some(span) = first_arg_fn_span(call) else {
                    continue;
                };
                (name, kind, span)
            }
            AstKind::JSXAttribute(attr) => {
                let (name, kind) = match &attr.name {
                    JSXAttributeName::Identifier(ident) => {
                        let name = ident.name.as_str();
                        let Some(kind) = BoundaryKind::from_callee_name(name) else {
                            continue;
                        };
                        (name, kind)
                    }
                    JSXAttributeName::NamespacedName(ns) if ns.namespace.name == "on" => {
                        (ns.name.name.as_str(), BoundaryKind::ClientQrl)
                    }
                    _ => continue,
                };
                let Some(JSXAttributeValue::ExpressionContainer(container)) = &attr.value else {
                    continue;
                };
                let span = match &container.expression {
                    JSXExpression::ArrowFunctionExpression(f) => f.span,
                    JSXExpression::FunctionExpression(f) => f.span,
                    _ => continue,
                };
                (name, kind, span)
            }
            _ => continue,
        };

        let symbol = format!("{callee_name}_{qrl_counter}");
        qrl_counter += 1;
        let qrl_id = QrlId::from_symbol(module_path, &symbol);

        let analysis = analyze_captures(
            module_path,
            source_text,
            semantic,
            fn_span,
            &server_symbols,
            &non_serializable,
            &signal_symbols,
            &local_components,
            &views.imports,
            kind == BoundaryKind::Component,
        );

        for err in analysis.errors {
            if !errors.iter().any(|e: &TreError| e.code == err.code && e.location == err.location && e.what == err.what) {
                errors.push(err);
            }
        }
        for notice in analysis.notices {
            if !notices.iter().any(|n: &CompilerNotice| n.code == notice.code && n.location == notice.location) {
                notices.push(notice);
            }
        }

        qrl_by_span_start.insert(fn_span.start, (qrl_id.clone(), analysis.captures.clone()));
        if kind == BoundaryKind::Component {
            component_spans.push((symbol.clone(), qrl_id.clone(), fn_span));
        }

        let body_slice = slice_span(source_text, fn_span);
        let (code, source_map) = match emit_client_qrl_module(
            module_path,
            &symbol,
            &qrl_id,
            &analysis.captures,
            body_slice,
            kind == BoundaryKind::WasmQrl,
            (source_maps && kind == BoundaryKind::ClientQrl).then_some((source_text, fn_span.start as usize)),
        ) {
            Ok(code) => code,
            Err(error) => {
                let (line, column) = offset_to_line_col(source_text, fn_span.start);
                errors.push(error.with_location(format!("{module_path}:{line}:{column}")));
                continue;
            }
        };

        qrl_chunks.push(CompiledQrl {
            id: qrl_id,
            symbol,
            kind,
            captures: analysis.captures,
            narrowed_from: analysis.narrowed_from,
            code,
            source_map,
            is_wasm: kind == BoundaryKind::WasmQrl,
        });
    }

    if !errors.is_empty() {
        return Err(errors);
    }

    // Lower `component$` JSX ASTs into zero-JS AOT templates + native Rust SSR code.
    let mut aot_components = Vec::new();
    let mut rust_ssr_code = String::new();
    let mut next_suspense_id = 0;
    for (comp_name, comp_qrl_id, comp_span) in &component_spans {
        let mut signal_slots = BTreeMap::new();
        let mut signal_defaults = BTreeMap::new();
        for (span, name, initial) in &signal_declarations {
            let owned = span_contains(*comp_span, *span)
                && !component_spans.iter().any(|(_, _, nested)| {
                    nested != comp_span && span_contains(*comp_span, *nested) && span_contains(*nested, *span)
                });
            if !owned {
                continue;
            }
            let (line, column) = offset_to_line_col(source_text, span.start);
            let location = || format!("{module_path}:{line}:{column}");
            let Some(value) = initial else {
                errors.push(TreError::from_code(
                    TreCode::Q0104,
                    format!("unsupported AOT initializer for `{name}`: use a string, number, boolean or null literal"),
                ).with_location(location()));
                continue;
            };
            let slot = signal_slots.len() as u32;
            if signal_slots.insert(name.clone(), slot).is_some() {
                errors.push(TreError::from_code(TreCode::Q0104, format!("shadowed AOT signal `{name}`"))
                    .with_location(location()));
            }
            signal_defaults.insert(slot, value.clone());
        }
        let mut aot_ctx = aot::AotBuildContext {
            module_path,
            source: source_text,
            qrl_by_span_start: &qrl_by_span_start,
            signal_slots: &signal_slots,
            signal_defaults: &signal_defaults,
            live_topics: &live_var_topics,
            live_defaults: &live_var_defaults,
            local_components: &local_components,
            views: &views,
            view: None,
            next_suspense_id,
            diagnostics: Vec::new(),
            loop_vars: Vec::new(),
            loop_scope_start: 0,
            inlined_frames: Vec::new(),
            automatic_id_prefix: comp_qrl_id.as_str(),
            automatic_id_count: 0,
            ui_form: None,
            ui_label: None,
        };
        for node in semantic.nodes().iter() {
            match node.kind() {
                AstKind::ArrowFunctionExpression(f) if f.span == *comp_span => {
                    let aot_opt = match &f.body {
                        ArrowFunctionBody::FunctionBody(body) => aot::lower_jsx_from_fn_body(
                            comp_name.clone(),
                            comp_qrl_id.as_str().to_string(),
                            &body.statements,
                            &mut aot_ctx,
                        ),
                        other => {
                            if let Some(expr) = other.as_expression() {
                                let mut ops = Vec::new();
                                aot::lower_expression(expr, &mut aot_ctx, &mut ops);
                                (!ops.is_empty()).then(|| tre_core::AotComponent {
                                    name: comp_name.clone(),
                                    qrl_id: comp_qrl_id.as_str().to_string(),
                                    signal_slots: Vec::new(),
                                    signal_defaults: BTreeMap::new(),
                                    ops,
                                })
                            } else {
                                None
                            }
                        }
                    };
                    if let Some(aot_comp) = aot_opt {
                        rust_ssr_code.push_str(&aot::emit_rust_ssr_fn(&aot_comp));
                        rust_ssr_code.push('\n');
                        aot_components.push(aot_comp);
                    }
                    break;
                }
                AstKind::Function(f) if f.span == *comp_span => {
                    if let Some(body) = &f.body {
                        if let Some(aot_comp) = aot::lower_jsx_from_fn_body(
                            comp_name.clone(),
                            comp_qrl_id.as_str().to_string(),
                            &body.statements,
                            &mut aot_ctx,
                        ) {
                            rust_ssr_code.push_str(&aot::emit_rust_ssr_fn(&aot_comp));
                            rust_ssr_code.push('\n');
                            aot_components.push(aot_comp);
                        }
                    }
                    break;
                }
                _ => {}
            }
        }
        next_suspense_id = aot_ctx.next_suspense_id;
        errors.extend(aot_ctx.diagnostics);
    }
    if matches!(session, Some(tre_core::manifest::SessionPolicy::Login | tre_core::manifest::SessionPolicy::Logout)) {
        if has_action {
            errors.push(TreError::from_code(TreCode::Q0104,
                "login and logout session routes provide their own POST handler").with_location(module_path));
        }
        has_action = true;
    }

    match params_module_bindings(&program, module_path, source_text) {
        Ok(bindings) if !bindings.is_empty() => {
            for code in js_loader.iter_mut().chain(js_action.iter_mut())
                .chain(js_stream_loaders.values_mut())
                .chain(mcp_tools.iter_mut().filter_map(|tool| tool.handler_js.as_mut()))
            {
                *code = format!("(function(){{{bindings}return {code};}})()");
            }
        }
        Ok(_) => {}
        Err(error) => errors.push(error),
    }
    match aot_components.first().map(AotComponent::deferred_slots).transpose() {
        Ok(slots) => {
            let slots = slots.unwrap_or_default();
            for name in slots.keys() {
                if !js_stream_loaders.contains_key(*name) {
                    errors.push(deferred_error(module_path, format!("deferred panel `{name}` has no loader in `stream`")));
                }
            }
            for name in js_stream_loaders.keys() {
                if !slots.contains_key(name.as_str()) {
                    errors.push(deferred_error(module_path, format!("stream loader `{name}` has no matching deferred panel")));
                }
            }
        }
        Err(error) => errors.push(error.with_location(module_path)),
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    // The compiled Icon has no browser implementation. Keep resumable
    // handlers, but omit the shadow component chunk once AOT has lowered it.
    if views.modules.contains_key(TRE_ICONS_MODULE) {
        qrl_chunks.retain(|chunk| {
            chunk.kind != BoundaryKind::Component || !aot_components.iter().any(|component| {
                component.qrl_id == chunk.id.as_str() && icons::has_icons(component)
            })
        });
    }

    let server_stub = emit_server_stub(module_path, &qrl_chunks, has_loader, has_action, &live_topics);

    Ok(CompileOutput {
        module_path: module_path.to_string(),
        qrl_chunks,
        aot_components,
        server_exports,
        live_topics,
        has_loader,
        has_action,
        dev_handler_offsets,
        js_loader,
        session,
        js_action,
        js_stream_loaders,
        mcp_tools,
        css_imports,
        view_css_imports: views.styles,
        stylesheets: Vec::new(),
        notices,
        server_stub,
        rust_ssr_code,
    })
}

fn session_export_error(module_path: &str) -> TreError {
    TreError::from_code(TreCode::Q0104, "declare export const session as the literal login, required or logout")
        .with_location(module_path)
}

fn params_module_bindings(
    program: &oxc_ast::ast::Program<'_>, module_path: &str, source: &str,
) -> Result<String, TreError> {
    let mut prelude = String::new();
    let mut imports = BTreeMap::new();
    let mut namespaces = BTreeSet::new();
    for statement in &program.body {
        let Statement::ImportDeclaration(import) = statement else { continue };
        if import.source.value.as_str() != Some("@tre/params") || import.import_kind.is_type() {
            continue;
        }
        for specifier in import.specifiers.iter().flatten() {
            match specifier {
                ImportDeclarationSpecifier::ImportNamespaceSpecifier(ns) => {
                    namespaces.insert(ns.local.name.as_str());
                    prelude.push_str(&format!("const {}=__treParams;", ns.local.name));
                }
                ImportDeclarationSpecifier::ImportSpecifier(named) if !named.import_kind.is_type() => {
                    let name = named.imported.name().as_str();
                    imports.insert(named.local.name.as_str(), name);
                    prelude.push_str(&format!("const {}=__treParams[{}];", named.local.name,
                        serde_json::to_string(name).expect("import name")));
                }
                _ => {}
            }
        }
    }
    if prelude.is_empty() {
        return Ok(prelude);
    }
    let imported = |callee: &Expression<'_>| {
        match callee {
            Expression::Identifier(id) => imports.get(id.name.as_str()).copied(),
            Expression::StaticMemberExpression(member) => match &member.object {
                Expression::Identifier(ns) if namespaces.contains(ns.name.as_str()) => {
                    // Match fixed exported spellings so the result borrows no AST node.
                    match member.property.name.as_str() {
                        "defineParams" => Some("defineParams"),
                        "string" => Some("string"),
                        "int" => Some("int"),
                        "bool" => Some("bool"),
                        "oneOf" => Some("oneOf"),
                        "list" => Some("list"),
                        _ => None,
                    }
                }
                _ => None,
            },
            _ => None,
        }
    };

    let mut schemas = String::new();
    for statement in &program.body {
        let vars = match statement {
            Statement::VariableDeclaration(vars) => vars,
            Statement::ExportDeclaration(export) => {
                let Declaration::VariableDeclaration(vars) = &export.declaration else { continue };
                vars
            }
            _ => continue,
        };
        for var in &vars.declarations {
            let Some(Expression::CallExpression(call)) = &var.init else { continue };
            if imported(&call.callee) != Some("defineParams") {
                continue;
            }
            let argument = call.arguments.first().and_then(|arg| arg.as_expression()).map(Expression::get_inner_expression);
            let schema = match argument {
                Some(Expression::ObjectExpression(obj)) if call.arguments.len() == 1 => obj.properties.iter().all(|prop| {
                    let ObjectPropertyKind::ObjectProperty(prop) = prop else { return false };
                    let Expression::CallExpression(codec) = prop.value.get_inner_expression() else { return false };
                    !prop.computed && !prop.method && !prop.shorthand
                        && matches!(imported(&codec.callee), Some("string" | "int" | "bool" | "oneOf" | "list"))
                        && codec.arguments.iter().all(|arg| arg.as_expression().is_some_and(params_literal))
                }),
                _ => false,
            };
            if vars.kind != VariableDeclarationKind::Const || !schema
                || !matches!(var.id, BindingPattern::BindingIdentifier(_))
            {
                return Err(views::diagnostic(module_path, source, var.span,
                    "use a top-level const schema with inline built-in @tre/params codecs and literal options"));
            }
            schemas.push_str("const ");
            schemas.push_str(slice_span(source, var.span));
            schemas.push_str(";\n");
        }
    }
    if !schemas.is_empty() {
        prelude.push_str(&transpile_ts_to_esm(module_path, &schemas)?);
    }
    Ok(prelude)
}

fn params_literal(expression: &Expression<'_>) -> bool {
    let expression = expression.get_inner_expression();
    match expression {
        Expression::UnaryExpression(unary) => matches!(unary.operator.as_str(), "-" | "+")
            && matches!(unary.argument.get_inner_expression(), Expression::NumericLiteral(_)),
        // Reuse the JSON literal checks, excluding dynamic values and spreads.
        _ => expr_to_json_literal(expression).is_some(),
    }
}

fn collect_css_imports(
    program: &oxc_ast::ast::Program<'_>,
    module_path: &str,
    source: &str,
) -> Result<Vec<String>, TreError> {
    let mut css_imports = Vec::new();
    for statement in &program.body {
        let Statement::ImportDeclaration(import) = statement else { continue };
        let Some(path) = import.source.value.as_str() else { continue };
        let motion = matches!(path, TRE_MOTION | TRE_MOTION_CSS);
        if !motion && !path.ends_with(".css") { continue; }
        if !(motion || path.starts_with("./") || path.starts_with("../"))
            || import.specifiers.as_ref().is_some_and(|specifiers| !specifiers.is_empty())
        {
            return Err(views::diagnostic(module_path, source, import.span,
                "CSS requires a local side-effect import or the bundled @tre/motion stylesheet"));
        }
        css_imports.push(if motion { TRE_MOTION_CSS } else { path }.to_owned());
    }
    Ok(css_imports)
}

fn validate_view_bindings(
    semantic: &Semantic<'_>,
    imports: &views::ViewImports,
    module_path: &str,
    source: &str,
) -> Result<(), TreError> {
    if imports.is_empty() {
        return Ok(());
    }
    let scoping = semantic.scoping();
    let nodes = semantic.nodes();
    for symbol in scoping.symbol_ids().filter(|symbol| imports.contains_key(scoping.symbol_name(*symbol))) {
        let name = scoping.symbol_name(symbol);
        if scoping.symbol_scope_id(symbol) != scoping.root_scope_id() {
            return Err(views::diagnostic(module_path, source, scoping.symbol_span(symbol),
                format!("local binding shadows imported view `{name}`")));
        }
        for reference in scoping.get_resolved_reference_ids(symbol) {
            let reference = scoping.get_reference(*reference);
            if !reference.is_read() && !reference.is_write() {
                continue;
            }
            let node = nodes.get_node(reference.node_id());
            if !is_jsx_tag_reference(semantic, node.id()) {
                return Err(views::diagnostic(module_path, source, node.kind().span(),
                    format!("view `{name}` can only be used as a JSX tag")));
            }
        }
    }
    Ok(())
}

fn is_jsx_tag_reference(semantic: &Semantic<'_>, node: oxc_semantic::NodeId) -> bool {
    let nodes = semantic.nodes();
    let parent = nodes.parent_node(node);
    let grandparent = nodes.parent_node(parent.id());
    [parent.kind(), grandparent.kind()].into_iter().any(|kind| {
        matches!(kind, AstKind::JSXOpeningElement(_) | AstKind::JSXClosingElement(_))
    })
}

fn deferred_error(module_path: &str, message: impl Into<String>) -> TreError {
    TreError::from_code(TreCode::Q0104, message).with_location(module_path)
}

fn extract_stream_loaders(
    expr: &Expression<'_>, source_text: &str, module_path: &str,
) -> Result<BTreeMap<String, String>, TreError> {
    let Expression::ObjectExpression(object) = expr else {
        return Err(deferred_error(module_path, "export `stream` as an object of named loaders"));
    };
    let mut loaders = BTreeMap::new();
    for property in &object.properties {
        let ObjectPropertyKind::ObjectProperty(property) = property else {
            return Err(deferred_error(module_path, "`stream` loaders must have static names"));
        };
        let name = match &property.key {
            PropertyKey::StaticIdentifier(key) => Some(key.name.as_str()),
            PropertyKey::StringLiteral(key) => key.value.as_str(),
            _ => None,
        }.filter(|name| {
            !name.is_empty() && name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        }).ok_or_else(|| deferred_error(module_path, "invalid `stream` loader name"))?;
        // Method shorthand requires preserving a different source wrapper than inline callbacks.
        let code = (!property.method).then(|| extract_js_handler_from_expr(&property.value, source_text))
            .flatten().ok_or_else(|| deferred_error(module_path, format!("stream loader `{name}` needs an inline function")))?;
        if loaders.insert(name.to_owned(), code).is_some() {
            return Err(deferred_error(module_path, format!("duplicate stream loader `{name}`")));
        }
    }
    Ok(loaders)
}

fn is_stub_stmts(stmts: &[Statement<'_>]) -> bool {
    stmts.is_empty() || matches!(stmts, [Statement::ThrowStatement(_)])
}

fn transpile_wrapped_fn(raw: &str) -> Option<String> {
    let cleaned = raw.trim().strip_prefix("export ").unwrap_or(raw.trim());
    let wrapped = format!("({cleaned});");
    let js = transpile_minified_ts_to_esm("handler.ts", &wrapped).ok()?;
    Some(js.trim().trim_end_matches(';').trim().to_string())
}

fn extract_js_handler_from_fn(
    f: &oxc_ast::ast::Function<'_>,
    source_text: &str,
) -> Option<String> {
    if f.body.as_ref().is_none_or(|b| is_stub_stmts(&b.statements)) {
        return None;
    }
    transpile_wrapped_fn(slice_span(source_text, f.span))
}

fn extract_js_handler_from_expr(expr: &Expression<'_>, source_text: &str) -> Option<String> {
    let span = match expr {
        Expression::ArrowFunctionExpression(f) => {
            if let ArrowFunctionBody::FunctionBody(fb) = &f.body {
                if is_stub_stmts(&fb.statements) {
                    return None;
                }
            }
            f.span
        }
        Expression::FunctionExpression(f) => {
            if f.body.as_ref().is_none_or(|b| is_stub_stmts(&b.statements)) {
                return None;
            }
            f.span
        }
        _ => return None,
    };
    transpile_wrapped_fn(slice_span(source_text, span))
}

fn extract_non_stub_js_handler(
    call: &oxc_ast::ast::CallExpression<'_>,
    source_text: &str,
) -> Option<String> {
    let expr = call.arguments.first()?.as_expression()?;
    extract_js_handler_from_expr(expr, source_text)
}

fn collect_mcp_tools_from_expr(
    expr: &Expression<'_>,
    source_text: &str,
) -> Vec<CompiledMcpTool> {
    match expr {
        Expression::ParenthesizedExpression(p) => collect_mcp_tools_from_expr(&p.expression, source_text),
        Expression::CallExpression(call) if call_callee_name(&call.callee) == Some("tool") => {
            extract_mcp_tool(call, source_text).into_iter().collect()
        }
        Expression::ArrayExpression(arr) => arr
            .elements
            .iter()
            .filter_map(|el| el.as_expression())
            .flat_map(|e| collect_mcp_tools_from_expr(e, source_text))
            .collect(),
        _ => Vec::new(),
    }
}

fn expr_to_json_literal(expr: &Expression<'_>) -> Option<serde_json::Value> {
    match expr {
        Expression::ParenthesizedExpression(p) => expr_to_json_literal(&p.expression),
        Expression::StringLiteral(s) => s.value.as_str().map(|v| serde_json::Value::String(v.to_string())),
        Expression::NumericLiteral(n) => {
            if n.value.fract() == 0.0 && n.value.abs() <= 9_007_199_254_740_991.0 {
                Some(serde_json::json!(n.value as i64))
            } else {
                Some(serde_json::json!(n.value))
            }
        }
        Expression::BooleanLiteral(b) => Some(serde_json::Value::Bool(b.value)),
        Expression::NullLiteral(_) => Some(serde_json::Value::Null),
        Expression::ArrayExpression(arr) => {
            let mut items = Vec::with_capacity(arr.elements.len());
            for el in &arr.elements {
                items.push(expr_to_json_literal(el.as_expression()?)?);
            }
            Some(serde_json::Value::Array(items))
        }
        Expression::ObjectExpression(obj) => {
            let mut map = serde_json::Map::new();
            for prop in &obj.properties {
                let ObjectPropertyKind::ObjectProperty(kv) = prop else {
                    return None;
                };
                let key = match &kv.key {
                    PropertyKey::StaticIdentifier(id) => id.name.as_str().to_string(),
                    PropertyKey::StringLiteral(s) => s.value.as_str()?.to_string(),
                    _ => return None,
                };
                map.insert(key, expr_to_json_literal(&kv.value)?);
            }
            Some(serde_json::Value::Object(map))
        }
        _ => None,
    }
}

fn parse_mcp_schema_expr(expr: &Expression<'_>) -> Option<serde_json::Value> {
    let val = expr_to_json_literal(expr)?;
    let obj = val.as_object()?;
    if obj.contains_key("type") || obj.contains_key("properties") {
        return Some(val);
    }
    // Support ergonomic shorthand `{ title: "string", count: "number?", tags: "string[]" }`.
    let mut props = serde_json::Map::new();
    let mut required = Vec::new();
    for (k, v) in obj {
        if let Some(raw_ty) = v.as_str() {
            let (ty_str, optional) = match raw_ty.strip_suffix('?') {
                Some(inner) => (inner, true),
                None => (raw_ty, false),
            };
            let schema = if let Some(elem) = ty_str.strip_suffix("[]") {
                serde_json::json!({ "type": "array", "items": { "type": elem } })
            } else {
                serde_json::json!({ "type": ty_str })
            };
            props.insert(k.clone(), schema);
            if !optional {
                required.push(serde_json::Value::String(k.clone()));
            }
        } else if v.is_object() {
            props.insert(k.clone(), v.clone());
            required.push(serde_json::Value::String(k.clone()));
        }
    }
    let mut out = serde_json::json!({ "type": "object", "properties": props });
    if !required.is_empty() {
        out["required"] = serde_json::Value::Array(required);
    }
    Some(out)
}

fn extract_mcp_tool(
    call: &oxc_ast::ast::CallExpression<'_>,
    source_text: &str,
) -> Option<CompiledMcpTool> {
    let first = call.arguments.first()?.as_expression()?;
    let name = match first {
        Expression::StringLiteral(lit) => lit.value.as_str()?.to_string(),
        _ => return None,
    };
    let mut description = String::new();
    let mut handler_js = None;
    let mut input_schema = None;
    if let Some(Expression::ObjectExpression(obj)) = call.arguments.get(1).and_then(|a| a.as_expression()) {
        for prop in &obj.properties {
            if let ObjectPropertyKind::ObjectProperty(kv) = prop {
                let key = match &kv.key {
                    PropertyKey::StaticIdentifier(id) => id.name.as_str(),
                    _ => continue,
                };
                match key {
                    "description" => {
                        if let Expression::StringLiteral(s) = &kv.value {
                            if let Some(d) = s.value.as_str() {
                                description = d.to_string();
                            }
                        }
                    }
                    "schema" | "inputSchema" | "parameters" => {
                        input_schema = parse_mcp_schema_expr(&kv.value);
                    }
                    "run" => {
                        handler_js = extract_js_handler_from_expr(&kv.value, source_text);
                    }
                    _ => {}
                }
            }
        }
    }
    Some(CompiledMcpTool {
        name,
        description,
        handler_js,
        input_schema,
    })
}

fn first_param_name(params: &oxc_ast::ast::FormalParameters<'_>) -> Option<String> {
    let first = params.items.first()?;
    match &first.pattern {
        BindingPattern::BindingIdentifier(ident) => Some(ident.name.to_string()),
        _ => None,
    }
}

fn extract_local_from_expr<'a>(expr: &'a Expression<'a>) -> Option<aot::LocalComponent<'a>> {
    match expr {
        Expression::ParenthesizedExpression(p) => extract_local_from_expr(&p.expression),
        Expression::ArrowFunctionExpression(arrow) => {
            let props_param = first_param_name(&arrow.params);
            let body = match &arrow.body {
                ArrowFunctionBody::FunctionBody(fb) => aot::LocalBody::Stmts(&fb.statements),
                other => aot::LocalBody::Expr(other.as_expression()?),
            };
            Some(aot::LocalComponent { props_param, body })
        }
        Expression::FunctionExpression(f) => {
            let body = f.body.as_ref()?;
            Some(aot::LocalComponent {
                props_param: first_param_name(&f.params),
                body: aot::LocalBody::Stmts(&body.statements),
            })
        }
        Expression::CallExpression(call)
            if call_callee_name(&call.callee) == Some("component$") =>
        {
            let first = call.arguments.first()?.as_expression()?;
            extract_local_from_expr(first)
        }
        _ => None,
    }
}

fn collect_local_components<'a>(semantic: &Semantic<'a>) -> BTreeMap<String, aot::LocalComponent<'a>> {
    let mut map = BTreeMap::new();
    let scoping = semantic.scoping();
    let root_scope = scoping.root_scope_id();

    for node in semantic.nodes().iter() {
        match node.kind() {
            AstKind::Function(f) => {
                if let (Some(id), Some(body)) = (&f.id, &f.body) {
                    let sym = id.symbol_id();
                    if scoping.symbol_scope_id(sym) == root_scope {
                        let name = id.name.as_str();
                        if name.as_bytes().first().is_some_and(u8::is_ascii_uppercase) {
                            map.insert(
                                name.to_string(),
                                aot::LocalComponent {
                                    props_param: first_param_name(&f.params),
                                    body: aot::LocalBody::Stmts(&body.statements),
                                },
                            );
                        }
                    }
                }
            }
            AstKind::VariableDeclarator(var) => {
                if let (Some(sym), Some(init)) = (binding_symbol_id(var, semantic), &var.init) {
                    if scoping.symbol_scope_id(sym) == root_scope {
                        let name = scoping.symbol_name(sym);
                        if name.as_bytes().first().is_some_and(u8::is_ascii_uppercase) {
                            if let Some(comp) = extract_local_from_expr(init) {
                                map.insert(name.to_string(), comp);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    map
}

fn call_callee_name<'a>(callee: &'a Expression<'a>) -> Option<&'a str> {
    match callee {
        Expression::Identifier(ident) => Some(ident.name.as_str()),
        _ => None,
    }
}

fn first_arg_fn_span(call: &oxc_ast::ast::CallExpression<'_>) -> Option<Span> {
    let arg = call.arguments.first()?;
    let expr = arg.as_expression()?;
    match expr {
        Expression::ArrowFunctionExpression(f) => Some(f.span),
        Expression::FunctionExpression(f) => Some(f.span),
        _ => None,
    }
}

fn slice_span(source: &str, span: Span) -> &str {
    let start = span.start as usize;
    let end = (span.end as usize).min(source.len());
    &source[start..end]
}

fn offset_to_line_col(source: &str, offset: u32) -> (usize, usize) {
    let idx = (offset as usize).min(source.len());
    let prefix = &source[..idx];
    let line = prefix.bytes().filter(|&b| b == b'\n').count() + 1;
    let col = prefix.rsplit('\n').next().map(|s| s.chars().count() + 1).unwrap_or(1);
    (line, col)
}

fn parser_diagnostic(path: &str, source: &str, message: &str, labels: &[oxc_span::LabeledSpan]) -> TreError {
    let label = labels.iter().find(|label| label.primary()).or_else(|| labels.first());
    let location = if let Some(label) = label {
        let (line, column) = offset_to_line_col(source, label.offset());
        format!("{path}:{line}:{column}")
    } else {
        path.to_owned()
    };
    TreError::from_code(TreCode::Q0104, message).with_location(location)
}

#[derive(Default)]
struct CaptureAnalysis {
    captures: Vec<String>,
    narrowed_from: Vec<String>,
    errors: Vec<TreError>,
    notices: Vec<CompilerNotice>,
}

/// Identifies symbols originating from server-only imports or server hooks (`routeLoader$`, `server$`, `db`, etc.).
fn collect_server_symbols(
    program: &oxc_ast::ast::Program<'_>,
    semantic: &Semantic<'_>,
) -> BTreeSet<SymbolId> {
    let mut set = BTreeSet::new();
    let scoping = semantic.scoping();

    // 1. Imports from server modules (`giong-*`, `*-server`, `@tre/server`, `node:*`, `fs`, `pg`).
    for stmt in &program.body {
        if let Statement::ImportDeclaration(decl) = stmt {
            let Some(src) = decl.source.value.as_str() else {
                continue;
            };
            let is_server_mod = src.contains("server")
                || src.starts_with("node:")
                || src.starts_with("giong")
                || matches!(src, "fs" | "pg" | "postgres" | "redis" | "mysql2");
            if is_server_mod {
                if let Some(specs) = &decl.specifiers {
                    for spec in specs {
                        let local_name = match spec {
                            ImportDeclarationSpecifier::ImportSpecifier(s) => s.local.name.as_str(),
                            ImportDeclarationSpecifier::ImportDefaultSpecifier(s) => s.local.name.as_str(),
                            ImportDeclarationSpecifier::ImportNamespaceSpecifier(s) => s.local.name.as_str(),
                        };
                        for sym in scoping.symbol_ids() {
                            if scoping.symbol_name(sym) == local_name
                                && scoping.symbol_span(sym) == spec.span()
                            {
                                set.insert(sym);
                            }
                        }
                    }
                }
            }
        }
    }

    // 2. Variable bindings initialized via `server$(...)`, `defineWorker(...)`, `createPool(...)`, `db`, `secret*`, `env`,
    //    or Gióng-First exported route verb bindings (`get`, `post`, `put`, `del`, `patch`, `stream`, `mcp`).
    let root_scope = scoping.root_scope_id();
    for node in semantic.nodes().iter() {
        match node.kind() {
            AstKind::VariableDeclarator(var) => {
                if let Some(sym) = binding_symbol_id(var, semantic) {
                    let name = scoping.symbol_name(sym);
                    let name_lower = name.to_ascii_lowercase();
                    let init_is_server = var.init.as_ref().is_some_and(expr_is_server_only);
                    let suspicious_name = name_lower.contains("secret")
                        || name_lower.ends_with("pool")
                        || name_lower == "db";
                    let is_route_verb = scoping.symbol_scope_id(sym) == root_scope
                        && matches!(name, "get" | "post" | "put" | "del" | "patch" | "stream" | "mcp");
                    if init_is_server || suspicious_name || is_route_verb {
                        set.insert(sym);
                    }
                }
            }
            AstKind::Function(f) => {
                if let Some(id) = &f.id {
                    if let Some(sym) = id.symbol_id.get() {
                        if scoping.symbol_scope_id(sym) == root_scope
                            && matches!(id.name.as_str(), "get" | "post" | "put" | "del" | "patch" | "stream")
                        {
                            set.insert(sym);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    set
}

#[derive(Debug, Clone, Copy)]
enum NonSerKind {
    Function,
    Promise,
    ClassInstance,
    WeakCollection,
}

impl NonSerKind {
    fn label(self) -> &'static str {
        match self {
            Self::Function => "raw function",
            Self::Promise => "Promise",
            Self::ClassInstance => "class instance",
            Self::WeakCollection => "WeakMap/WeakSet",
        }
    }
}

fn collect_non_serializable_symbols(
    _program: &oxc_ast::ast::Program<'_>,
    semantic: &Semantic<'_>,
) -> BTreeMap<SymbolId, NonSerKind> {
    let mut map = BTreeMap::new();
    let scoping = semantic.scoping();

    // Variable initializers: functions, Promises, WeakMap/WeakSet, arbitrary `new Class()`.
    for node in semantic.nodes().iter() {
        let AstKind::VariableDeclarator(var) = node.kind() else {
            continue;
        };
        let Some(sym) = binding_symbol_id(var, semantic) else {
            continue;
        };
        let Some(init) = &var.init else {
            continue;
        };

        // Ignore Tre hooks/primitives (`useSignal`, `component$`, `routeLoader$`, etc.)
        if let Expression::CallExpression(call) = init {
            if let Some(name) = call_callee_name(&call.callee) {
                if name.ends_with('$')
                    || name.starts_with("use")
                    || matches!(name, "signal" | "live" | "tool" | "defineWorker")
                {
                    continue;
                }
                if name == "fetch" {
                    map.insert(sym, NonSerKind::Promise);
                    continue;
                }
            }
        }

        match init {
            Expression::ArrowFunctionExpression(_) | Expression::FunctionExpression(_) => {
                map.insert(sym, NonSerKind::Function);
            }
            Expression::NewExpression(ne) => {
                if let Expression::Identifier(ctor) = &ne.callee {
                    match ctor.name.as_str() {
                        "Date" | "Map" | "Set" | "Uint8Array" | "Int32Array" | "ArrayBuffer" => {}
                        "Promise" => {
                            map.insert(sym, NonSerKind::Promise);
                        }
                        "WeakMap" | "WeakSet" => {
                            map.insert(sym, NonSerKind::WeakCollection);
                        }
                        _ => {
                            map.insert(sym, NonSerKind::ClassInstance);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    // Also include inner `function` declarations inside components.
    for node in semantic.nodes().iter() {
        if let AstKind::Function(f) = node.kind() {
            if let Some(id) = &f.id {
                if let Some(sym) = id.symbol_id.get() {
                    let _ = scoping.symbol_name(sym);
                    map.entry(sym).or_insert(NonSerKind::Function);
                }
            }
        }
    }

    map
}

fn collect_signal_symbols(semantic: &Semantic<'_>) -> BTreeSet<SymbolId> {
    let mut set = BTreeSet::new();
    for node in semantic.nodes().iter() {
        let AstKind::VariableDeclarator(var) = node.kind() else {
            continue;
        };
        let Some(sym) = binding_symbol_id(var, semantic) else {
            continue;
        };
        let Some(Expression::CallExpression(call)) = &var.init else {
            continue;
        };
        if let Some(name) = call_callee_name(&call.callee) {
            if matches!(
                name,
                "useSignal"
                    | "useStore"
                    | "signal"
                    | "useComputed$"
                    | "useLiveSignal$"
                    | "live"
                    | "useSyncedStore$"
            ) {
                set.insert(sym);
            }
        }
    }
    set
}

fn binding_symbol_id(var: &VariableDeclarator<'_>, _semantic: &Semantic<'_>) -> Option<SymbolId> {
    match &var.id {
        BindingPattern::BindingIdentifier(ident) => ident.symbol_id.get(),
        _ => None,
    }
}

fn expr_is_server_only(expr: &Expression<'_>) -> bool {
    match expr {
        Expression::CallExpression(call) => {
            if let Some(name) = call_callee_name(&call.callee) {
                return matches!(name, "server$" | "createPool" | "connectDb" | "tool" | "defineWorker");
            }
            false
        }
        Expression::ArrayExpression(arr) => arr
            .elements
            .iter()
            .filter_map(|el| el.as_expression())
            .any(expr_is_server_only),
        Expression::StaticMemberExpression(mem) => {
            if let Expression::Identifier(obj) = &mem.object {
                return obj.name == "process" && mem.property.name == "env";
            }
            false
        }
        _ => false,
    }
}

fn analyze_captures(
    module_path: &str,
    source: &str,
    semantic: &Semantic<'_>,
    fn_span: Span,
    server_symbols: &BTreeSet<SymbolId>,
    non_serializable: &BTreeMap<SymbolId, NonSerKind>,
    signal_symbols: &BTreeSet<SymbolId>,
    local_components: &BTreeMap<String, aot::LocalComponent<'_>>,
    view_imports: &views::ViewImports,
    in_aot_component: bool,
) -> CaptureAnalysis {
    let mut res = CaptureAnalysis::default();
    let scoping = semantic.scoping();
    let nodes = semantic.nodes();

    // Check unresolved globals inside fn_span (e.g. `process`, `Bun`, `Deno`).
    for (ident, refs) in scoping.root_unresolved_references() {
        if matches!(ident.as_str(), "process" | "Bun" | "Deno" | "require") {
            for ref_id in refs {
                let r = scoping.get_reference(*ref_id);
                let r_span = nodes.get_node(r.node_id()).kind().span();
                if span_contains(fn_span, r_span) {
                    let (line, col) = offset_to_line_col(source, r_span.start);
                    res.errors.push(
                        TreError::from_code(
                            TreCode::Q0101,
                            format!("client QRL references server-only global `{ident}`"),
                        )
                        .with_location(format!("{module_path}:{line}:{col}")),
                    );
                }
            }
        }
    }

    let mut captured_set = BTreeSet::new();

    for sym_id in scoping.symbol_ids() {
        let decl_span = scoping.symbol_span(sym_id);
        // Declared inside the QRL itself -> not an outer capture.
        if span_contains(fn_span, decl_span) {
            continue;
        }

        let mut inner_refs = Vec::new();
        for ref_id in scoping.get_resolved_reference_ids(sym_id) {
            let r = scoping.get_reference(*ref_id);
            if !r.is_read() && !r.is_write() {
                continue;
            }
            let node = nodes.get_node(r.node_id());
            let r_span = node.kind().span();
            if span_contains(fn_span, r_span) {
                inner_refs.push((node.id(), r_span));
            }
        }

        if inner_refs.is_empty() {
            continue;
        }

        let sym_name = scoping.symbol_name(sym_id);
        if view_imports.contains_key(sym_name)
            && scoping.symbol_scope_id(sym_id) == scoping.root_scope_id()
            && !in_aot_component
        {
            res.errors.push(views::diagnostic(module_path, source, inner_refs[0].1,
                format!("view `{sym_name}` is only available in SSR JSX")));
            continue;
        }
        if (local_components.contains_key(sym_name) || view_imports.contains_key(sym_name))
            && inner_refs.iter().all(|(nid, _)| is_jsx_tag_reference(semantic, *nid))
        {
            continue;
        }
        let first_span = inner_refs[0].1;
        let (line, col) = offset_to_line_col(source, first_span.start);
        let loc = format!("{module_path}:{line}:{col}");

        // 1. Server-only leak check (TRE-Q0101)
        if server_symbols.contains(&sym_id) {
            res.errors.push(
                TreError::from_code(
                    TreCode::Q0101,
                    format!("client QRL captures server-only binding `{sym_name}`"),
                )
                .with_location(loc),
            );
            continue;
        }

        // 2. Non-serializable check (TRE-Q0102)
        if let Some(kind) = non_serializable.get(&sym_id) {
            res.errors.push(
                TreError::from_code(
                    TreCode::Q0102,
                    format!(
                        "client QRL captures non-serializable {} `{sym_name}`",
                        kind.label()
                    ),
                )
                .with_location(loc),
            );
            continue;
        }

        // 3. AST Property Narrowing check (TRE-Q0103) — never narrow reactive Signal bindings.
        let mut accessed_props = BTreeSet::new();
        let mut can_narrow = !signal_symbols.contains(&sym_id);
        for (ref_node_id, _) in &inner_refs {
            if !can_narrow {
                break;
            }
            let parent = nodes.parent_node(*ref_node_id);
            if let AstKind::StaticMemberExpression(mem) = parent.kind() {
                if let Expression::Identifier(obj_id) = &mem.object {
                    if obj_id.name == sym_name {
                        let gp = nodes.parent_node(parent.id());
                        let is_method_callee = matches!(
                            gp.kind(),
                            AstKind::CallExpression(call) if call.callee.span() == parent.span()
                        );
                        let is_mutated = matches!(
                            gp.kind(),
                            AstKind::AssignmentExpression(_) | AstKind::UpdateExpression(_)
                        );
                        if is_method_callee || is_mutated {
                            can_narrow = false;
                            break;
                        }
                        accessed_props.insert(mem.property.name.to_string());
                        continue;
                    }
                }
            }
            can_narrow = false;
            break;
        }

        if can_narrow && !accessed_props.is_empty() {
            res.narrowed_from.push(sym_name.to_string());
            res.notices.push(CompilerNotice {
                code: TreCode::Q0103,
                message: format!(
                    "narrowed capture `{sym_name}` to [{}]",
                    accessed_props
                        .iter()
                        .map(|p| format!("{sym_name}.{p}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                location: loc,
            });
            for prop in accessed_props {
                captured_set.insert(format!("{sym_name}.{prop}"));
            }
        } else {
            captured_set.insert(sym_name.to_string());
        }
    }

    res.captures = captured_set.into_iter().collect();
    res
}

fn span_contains(outer: Span, inner: Span) -> bool {
    inner.start >= outer.start && inner.end <= outer.end
}

fn emit_client_qrl_module(
    module_path: &str,
    symbol: &str,
    id: &QrlId,
    captures: &[String],
    fn_source: &str,
    is_wasm: bool,
    origin: Option<(&str, usize)>,
) -> Result<(String, Option<String>), TreError> {
    let mut raw_tsx = String::from(
        "// Generated by tre-compiler (Oxc)\nimport { useLexicalScope } from './kernel.js';\n",
    );
    let rewritten;
    let (body, suffix) = if captures.is_empty() {
        raw_tsx.push_str(&format!("export const {id}_{symbol} = "));
        (fn_source, ";\n")
    } else {
        let locals: Vec<String> = captures.iter().map(|capture| capture.replace('.', "_")).collect();
        raw_tsx.push_str(&format!(
            "export const {id}_{symbol} = (...__args) => {{\n  const [{}] = useLexicalScope();\n  return (",
            locals.join(", ")
        ));
        rewritten = rewrite_narrowed_refs(fn_source, captures);
        // Replacing dots with underscores preserves the offsets of the wrapped function.
        debug_assert_eq!(fn_source.len(), rewritten.len());
        (rewritten.as_str(), ")(...__args);\n};\n")
    };
    let body_start = raw_tsx.len();
    raw_tsx.push_str(body);
    let body_end = raw_tsx.len();
    raw_tsx.push_str(suffix);
    if is_wasm {
        raw_tsx.push_str(&format!("export const __tre_wasm_{id} = true;\n"));
    }

    // Transpile TS types + JSX down to pure browser ESM JavaScript via Oxc Transformer.
    let virtual_tsx = if module_path.ends_with(".tsx") {
        format!("{id}.tsx")
    } else {
        format!("{id}.ts")
    };
    if let Some((source, offset)) = origin {
        transpile::transpile_mapped_qrl(&virtual_tsx, &raw_tsx, body_start..body_end, module_path, source, offset)
    } else {
        transpile::transpile_ts_to_esm(&virtual_tsx, &raw_tsx).map(|code| (code, None))
    }
}

fn rewrite_narrowed_refs(fn_source: &str, captures: &[String]) -> String {
    let mut out = fn_source.to_string();
    for cap in captures {
        if cap.contains('.') {
            let local = cap.replace('.', "_");
            out = out.replace(cap, &local);
        }
    }
    out
}

fn emit_server_stub(
    module_path: &str,
    chunks: &[CompiledQrl],
    has_loader: bool,
    has_action: bool,
    live_topics: &[String],
) -> String {
    let mut out = format!("// Tre Server Stub for {module_path}\n");
    out.push_str(&format!(
        "// loader={has_loader} action={has_action} live_topics={live_topics:?}\n"
    ));
    for c in chunks {
        out.push_str(&format!(
            "export const {} = \"/_tre/{}.js#{}\"; // captures={:?}\n",
            c.symbol, c.id, c.symbol, c.captures
        ));
    }
    out
}
