//! CLI engine for Tre Framework (`tre dev`, `tre check`, `tre build`, `tre explain`, `tre gen-docs`, `tre llms-txt`).

mod pg_bridge;
pub mod pin;
pub mod typegen;
pub mod docker;
pub mod test_runner;
mod loader_props;
mod loader_slots;
mod route_profile;
mod dev_indicator;
mod gzip_head;
mod flash;
mod session;
mod live_regions;
mod form_state;
mod native_read;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use giong::net::TcpListener;
use giong::sync::mpsc::{bounded, Receiver as BoundedReceiver};
use giong::sync::oneshot;
use giong_web::{App, Error as GiongWebError, Req, Response, Router, Server};
use serde_json::{json, Value};
pub use tre_bundler::style_delivery::StyleDelivery;
use tre_bundler::style_delivery::{inline_css_text, plan_inline_styles, validate_inline_styles};
use tre_bundler::{
    aot_uses_enhance, aot_uses_flash, aot_uses_headless, aot_uses_islands, bundle_routes, gzip_bytes, version_release_assets_for_routes, BundleArtifact, BundleOptions,
    CompiledRouteModule, PAGE_QRL_REGISTRY_ID,
};
use tre_compiler::compile_module_with_source_maps;
use tre_compiler::loader_plan::{NativeRead, ReadLoaderPlan, ReadProjection};
use tre_core::{AotComponent, ContainerId, SnapshotValue, TreCode, TreError};
use tre_live::{LiveBroker, LiveHub, RegionHub};
use tre_mcp::{is_valid_route_tool_name, RouteToolDef, TreMcpConfig};
use tre_router::{tre_error_response, BrowserTelemetrySnapshot, TreTelemetryHub};
use tre_ssr::{
    collect_deferred_panels, render_aot_component, render_deferred_panel, render_deferred_response,
    AotRenderContext, HtmlWriter, SsrPageSpec, SuspenseResult, SuspenseTask, WorkerJsIsolate,
};

/// Recursively collects `.ts` and `.tsx` files under `root`.
pub fn collect_source_files(root: &Path) -> Result<Vec<PathBuf>, String> {
    collect_files(root, false)
}

fn collect_files(root: &Path, include_css: bool) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    if root.is_file() {
        out.push(root.to_path_buf());
        return Ok(out);
    }
    let entries = fs::read_dir(root).map_err(|e| format!("read_dir {}: {e}", root.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if path.is_dir() {
            out.extend(collect_files(&path, include_css)?);
        } else {
            let extension = path.extension().and_then(|s| s.to_str());
            if matches!(extension, Some("ts" | "tsx")) || (include_css && extension == Some("css")) {
                out.push(path);
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Captures `(path -> modified_time)` for change detection in `tre dev`.
pub fn snapshot_mtimes(root: &Path) -> Result<BTreeMap<PathBuf, SystemTime>, String> {
    let files = collect_files(root, true)?;
    let mut map = BTreeMap::new();
    for f in files {
        if let Ok(meta) = fs::metadata(&f) {
            if let Ok(mtime) = meta.modified() {
                map.insert(f, mtime);
            }
        }
    }
    Ok(map)
}

/// Derives a URL route pattern from a file path relative to `src_root`.
pub fn route_pattern_from_path(src_root: &Path, file: &Path) -> String {
    let rel = file.strip_prefix(src_root).unwrap_or(file);
    let mut parts: Vec<String> = rel
        .with_extension("")
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .collect();
    if parts.last().is_some_and(|p| p == "index") {
        parts.pop();
    }
    if parts.is_empty() {
        return "/".to_string();
    }
    let mapped: Vec<String> = parts
        .into_iter()
        .map(|seg| {
            if let Some(inner) = seg.strip_prefix("[...").and_then(|s| s.strip_suffix(']')) {
                format!("{{*{inner}}}")
            } else if let Some(inner) = seg.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                format!("{{{inner}}}")
            } else {
                seg
            }
        })
        .collect();
    format!("/{}", mapped.join("/"))
}

fn route_shape(pattern: &str) -> String {
    pattern.split('/').map(|segment| {
        if segment.starts_with("{*") { "{*}" }
        else if segment.starts_with('{') { "{}" }
        else { segment }
    }).collect::<Vec<_>>().join("/")
}

fn is_layout_file(file: &Path) -> bool {
    matches!(
        file.file_stem().and_then(|s| s.to_str()),
        Some("layout" | "_layout")
    )
}

fn layout_scope_from_path(src_root: &Path, file: &Path) -> String {
    let rel = file.strip_prefix(src_root).unwrap_or(file);
    let parent = rel.parent().unwrap_or_else(|| Path::new(""));
    let segs: Vec<String> = parent
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .filter(|s| !s.is_empty() && s != ".")
        .collect();
    segs.join("/")
}

fn compose_layouts(
    chain: &[&tre_compiler::CompileOutput],
    output: &mut tre_compiler::CompileOutput,
) {
    // Apply from innermost layout outward so root layout wraps nested layouts and page.
    for layout_out in chain.iter().rev() {
        let mut styles = layout_out.stylesheets.clone();
        styles.append(&mut output.stylesheets);
        output.stylesheets = styles;
        if let Some(layout_aot) = layout_out.aot_components.first() {
            if let Some(page_aot) = output.aot_components.first() {
                output.aot_components[0] = layout_aot.wrap_child(page_aot);
            } else {
                output.aot_components.push(layout_aot.clone());
            }
        }
        for qrl in &layout_out.qrl_chunks {
            if !output.qrl_chunks.iter().any(|existing| existing.id == qrl.id) {
                output.qrl_chunks.push(qrl.clone());
            }
        }
        for topic in &layout_out.live_topics {
            if !output.live_topics.iter().any(|existing| existing == topic) {
                output.live_topics.push(topic.clone());
            }
        }
    }
}

fn layout_chain<'a>(scope: &str, layouts: &'a BTreeMap<String, tre_compiler::CompileOutput>) -> Vec<&'a tre_compiler::CompileOutput> {
    let mut chain = Vec::new();
    chain.extend(layouts.get(""));
    for (index, _) in scope.match_indices('/') {
        chain.extend(layouts.get(&scope[..index]));
    }
    if !scope.is_empty() {
        chain.extend(layouts.get(scope));
    }
    chain
}

struct RoutePlan {
    routes: Vec<CompiledRouteModule>,
    dev_handlers: BTreeMap<String, dev_indicator::HandlerSource>,
}

struct RouteSource {
    pattern: String,
    layout_scope: String,
    output: tre_compiler::CompileOutput,
}

const TRE_UI_SOURCE_ID: &str = "/@tre/ui/ui.view.tsx";
const TRE_UI_SOURCE: &str = include_str!("../embedded/packages/ui/ui.view.tsx");
const TRE_UI_CSS: &str = include_str!("../embedded/packages/ui/ui.css");

fn load_css_imports(root: &Path, file: &Path, output: &mut tre_compiler::CompileOutput) -> Result<(), TreError> {
    if output.css_imports.is_empty() && output.view_css_imports.is_empty() {
        return Ok(());
    }
    let parent = file.parent().filter(|path| !path.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let imports = output.view_css_imports.iter()
        .map(|(module, path)| {
            let directory = Path::new(module).parent().unwrap_or(Path::new(""));
            (module.as_str(), root.join(directory), path)
        })
        .chain(output.css_imports.iter().map(|path| (output.module_path.as_str(), parent.to_path_buf(), path)));
    let mut stylesheets = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut seen_ui = false;
    let mut seen_motion = false;
    for (module, parent, path) in imports {
        if path == tre_compiler::TRE_MOTION_CSS {
            if !seen_motion {
                stylesheets.push(include_str!("../embedded/packages/motion/motion.css").to_owned());
                seen_motion = true;
            }
            continue;
        }
        let error = |message| TreError::from_code(TreCode::Q0104, message).with_location(module);
        if module == TRE_UI_SOURCE_ID {
            if path != "./ui.css" {
                return Err(error(format!("unknown bundled @tre/ui stylesheet `{path}`")));
            }
            if !seen_ui {
                stylesheets.push(TRE_UI_CSS.to_owned());
                seen_ui = true;
            }
            continue;
        }
        let absolute = parent.join(path).canonicalize()
            .map_err(|e| error(format!("cannot resolve stylesheet `{path}`: {e}")))?;
        if !absolute.starts_with(root) {
            return Err(error(format!("stylesheet `{path}` is outside the route source root")));
        }
        if !seen.insert(absolute.clone()) {
            continue;
        }
        let stylesheet = fs::read_to_string(&absolute)
            .map_err(|e| error(format!("cannot read stylesheet `{path}`: {e}")))?;
        stylesheets.push(stylesheet);
    }
    output.stylesheets = stylesheets;
    Ok(())
}

/// Runs static compiler verification (`TRE-Q0101`..`Q0104`) on all `.ts`/`.tsx` files under `root`.
pub fn check_project(root: &Path) -> Result<Vec<CompiledRouteModule>, Vec<TreError>> {
    compile_route_plan(root, false).map(|plan| plan.routes)
}

fn route_source_directory(root: &Path) -> &Path {
    if root.is_file() {
        root.parent().filter(|path| !path.as_os_str().is_empty()).unwrap_or(Path::new("."))
    } else {
        root
    }
}

fn compile_route_plan(root: &Path, source_maps: bool) -> Result<RoutePlan, Vec<TreError>> {
    let files = collect_source_files(root)
        .map_err(|msg| vec![TreError::from_code(TreCode::Q0104, msg)])?;
    let source_root = route_source_directory(root);
    let canonical_root = source_root.canonicalize().map_err(|error| {
        vec![TreError::from_code(TreCode::Q0104, format!("cannot resolve route source root: {error}"))
            .with_location(source_root.to_string_lossy())]
    })?;
    let load_view = |module: &str, specifier: &str| {
        if specifier == tre_compiler::TRE_ICONS {
            return Ok((tre_compiler::TRE_ICONS_MODULE.to_owned(),
                include_str!("../embedded/packages/icons/icon.view.tsx").to_owned()));
        }
        if specifier == tre_compiler::TRE_LIVE {
            return Ok((tre_compiler::TRE_LIVE_MODULE.to_owned(),
                include_str!("../embedded/packages/live/region.view.tsx").to_owned()));
        }
        if specifier == tre_compiler::TRE_HEADLESS {
            return Ok((tre_compiler::TRE_HEADLESS_MODULE.to_owned(),
                include_str!("../embedded/packages/headless/primitives.view.tsx").to_owned()));
        }
        if matches!(specifier, tre_compiler::TRE_UI | tre_compiler::TRE_UI_VIEW) {
            return Ok((TRE_UI_SOURCE_ID.to_owned(), TRE_UI_SOURCE.to_owned()));
        }
        let parent = Path::new(module).parent().unwrap_or(Path::new(""));
        let file = canonical_root.join(parent).join(specifier).canonicalize()
            .map_err(|error| format!("cannot resolve view `{specifier}`: {error}"))?;
        let relative = file.strip_prefix(&canonical_root)
            .map_err(|_| format!("view `{specifier}` is outside the route source root"))?;
        let id = relative.to_str().ok_or_else(|| format!("view `{specifier}` has a non-UTF-8 path"))?;
        if !id.ends_with(".view.tsx") || !file.is_file() {
            return Err(format!("view `{specifier}` must resolve to a .view.tsx source file"));
        }
        let source = fs::read_to_string(&file)
            .map_err(|error| format!("cannot read view `{specifier}`: {error}"))?;
        Ok((id.to_owned(), source))
    };

    let mut modules = Vec::new();
    let mut layouts: BTreeMap<String, tre_compiler::CompileOutput> = BTreeMap::new();
    let mut route_entries = Vec::new();
    let mut patterns = BTreeMap::new();
    let mut seen_tools: BTreeMap<String, String> = BTreeMap::new();
    let mut dev_handlers = BTreeMap::new();
    let mut all_errors = Vec::new();

    for file in files {
        if file.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.ends_with(".view.tsx")) {
            continue;
        }
        let src = fs::read_to_string(&file).map_err(|e| {
            vec![TreError::from_code(
                TreCode::Q0104,
                format!("failed reading {}: {e}", file.display()),
            )]
        })?;
        let rel = file.strip_prefix(source_root).unwrap_or(&file);
        let rel_str = rel.to_string_lossy().to_string();
        match compile_module_with_source_maps(&rel_str, &src, &load_view, source_maps) {
            Ok(mut output) => {
                if let Err(error) = load_css_imports(&canonical_root, &file, &mut output) {
                    all_errors.push(error);
                    continue;
                }
                if is_layout_file(&file) {
                    if output.session.is_some() {
                        all_errors.push(TreError::from_code(TreCode::Q0104, "session policy belongs in a page route").with_location(rel_str));
                        continue;
                    }
                    if !output.js_stream_loaders.is_empty() {
                        all_errors.push(TreError::from_code(TreCode::Q0104, "deferred panels must be declared in a page route").with_location(rel_str));
                        continue;
                    }
                    let scope = layout_scope_from_path(root, &file);
                    if let Some(previous) = layouts.insert(scope.clone(), output) {
                        let prev_file = previous.module_path;
                        all_errors.push(
                            TreError::from_code(
                                TreCode::Q0104,
                                format!("conflicting layouts for scope `/{scope}` from `{prev_file}` and `{rel_str}`"),
                            )
                            .with_location(rel_str),
                        );
                    }
                    continue;
                }
                let route_pattern = route_pattern_from_path(root, &file);
                if !output.dev_handler_offsets.is_empty() && src.len() <= 256 * 1024 {
                    let source: Arc<str> = Arc::from(src);
                    for (&method, &offset) in &output.dev_handler_offsets {
                        dev_handlers.insert(format!("{method} {route_pattern}"), dev_indicator::HandlerSource {
                            file: rel_str.clone(),
                            source: source.clone(),
                            offset,
                        });
                    }
                }
                let shape = route_shape(&route_pattern);
                if route_pattern == "/_tre" || route_pattern.starts_with("/_tre/") {
                    all_errors.push(TreError::from_code(TreCode::Q0104, format!("reserved route `{route_pattern}`")));
                }
                if let Some((previous, previous_file)) = patterns.insert(shape, (route_pattern.clone(), rel_str.clone())) {
                    all_errors.push(TreError::from_code(TreCode::Q0104, format!(
                        "conflicting routes `{previous}` from `{previous_file}` and `{route_pattern}` from `{rel_str}`"
                    )).with_location(rel_str.clone()));
                }
                for tool in &output.mcp_tools {
                    if !is_valid_route_tool_name(&tool.name)
                        || dev_indicator::MCP_TOOLS.iter().any(|(name, _)| *name == tool.name)
                    {
                        all_errors.push(
                            TreError::from_code(
                                TreCode::Q0501,
                                format!("invalid MCP tool name `{}` in `{rel_str}`", tool.name),
                            )
                            .with_location(rel_str.clone()),
                        );
                    } else if let Some(prev_file) = seen_tools.insert(tool.name.clone(), rel_str.clone()) {
                        all_errors.push(
                            TreError::from_code(
                                TreCode::Q0501,
                                format!("duplicate MCP tool `{}` in `{prev_file}` and `{rel_str}`", tool.name),
                            )
                            .with_location(rel_str.clone()),
                        );
                    }
                }
                let scope = layout_scope_from_path(root, &file);
                route_entries.push(RouteSource { pattern: route_pattern, layout_scope: scope, output });
            }
            Err(errs) => all_errors.extend(errs),
        }
    }

    if !all_errors.is_empty() {
        return Err(all_errors);
    }
    for RouteSource { pattern, layout_scope, mut output } in route_entries {
        compose_layouts(&layout_chain(&layout_scope, &layouts), &mut output);
        if let Some(page) = output.aot_components.first_mut() {
            tre_compiler::icons::insert_sprite(page);
        }
        if let Err(error) = match_deferred_loaders(output.aot_components.first(), Some(&output.js_stream_loaders)) {
            all_errors.push(error.with_location(&output.module_path));
        }
        modules.push(CompiledRouteModule {
            route_pattern: pattern,
            output,
        });
    }
    if all_errors.is_empty() {
        validate_session_routes(modules.iter().map(|route| {
            (&*route.route_pattern, route.output.session, !route.output.mcp_tools.is_empty())
        })).map_err(|error| vec![error])?;
        let regions = live_regions::metadata(modules.iter().filter_map(|route| {
            Some((route.route_pattern.as_str(), route.output.aot_components.first()?))
        })).map_err(|error| vec![error])?;
        reject_private_regions(&regions, |pattern| modules.iter().any(|route| {
            route.route_pattern == pattern && route.output.session.is_some()
        })).map_err(|error| vec![error])?;
        Ok(RoutePlan { routes: modules, dev_handlers })
    } else {
        Err(all_errors)
    }
}

fn validate_session_routes(
    routes: impl Iterator<Item = (impl AsRef<str>, Option<tre_core::manifest::SessionPolicy>, bool)>,
) -> Result<(), TreError> {
    use tre_core::manifest::SessionPolicy;
    let mut login = false;
    let mut protected = false;
    for (pattern, policy, has_tools) in routes {
        let pattern = pattern.as_ref();
        if let Some(policy) = policy {
            if has_tools || (policy == SessionPolicy::Login && pattern != "/login") {
                return Err(TreError::from_code(TreCode::Q0104,
                    format!("invalid session route `{pattern}`: login must use /login and session routes cannot export MCP tools")));
            }
            login |= policy == SessionPolicy::Login;
            protected |= policy != SessionPolicy::Login;
        }
    }
    if protected && !login {
        return Err(TreError::from_code(TreCode::Q0104, "session-protected routes require a /login route"));
    }
    Ok(())
}

fn reject_private_regions(
    regions: &[tre_core::manifest::LiveRegionMeta],
    is_private: impl Fn(&str) -> bool,
) -> Result<(), TreError> {
    if let Some(region) = regions.iter().find(|region| is_private(&region.route)) {
        return Err(TreError::from_code(TreCode::Q0104,
            format!("public LiveRegion cannot render session route `{}`", region.route)));
    }
    Ok(())
}

/// Compiles, bundles, and writes `tre-manifest.json` + `/_tre/*.js` into `out_dir`.
pub fn build_project(src_root: &Path, out_dir: &Path) -> Result<BundleArtifact, Vec<TreError>> {
    build_project_with_style_delivery(src_root, out_dir, StyleDelivery::default())
}

pub fn build_project_with_style_delivery(
    src_root: &Path, out_dir: &Path, delivery: StyleDelivery,
) -> Result<BundleArtifact, Vec<TreError>> {
    build_project_output(src_root, out_dir, delivery, false)
}

#[doc(hidden)]
pub fn build_project_with_typegen(
    src_root: &Path, out_dir: &Path, delivery: StyleDelivery,
) -> Result<BundleArtifact, Vec<TreError>> {
    build_project_output(src_root, out_dir, delivery, true)
}

fn build_project_output(
    src_root: &Path, out_dir: &Path, delivery: StyleDelivery, typegen: bool,
) -> Result<BundleArtifact, Vec<TreError>> {
    let plan = compile_route_plan(src_root, false)?;
    let release = ProjectGeneration::prepare(&plan, true, delivery, false)?;
    let artifact = &release.bundle;

    fs::create_dir_all(out_dir).map_err(|e| {
        vec![TreError::from_code(
            TreCode::Q0104,
            format!("mkdir {}: {e}", out_dir.display()),
        )]
    })?;

    let manifest_json = serde_json::to_string_pretty(&artifact.manifest)
        .map_err(|e| vec![TreError::from_code(TreCode::Q0104, e.to_string())])?;
    for (url_path, bytes) in &artifact.assets {
        let rel = url_path.trim_start_matches('/');
        let dest = out_dir.join(rel);
        persist_asset(&dest, bytes).map_err(|e| {
            vec![TreError::from_code(
                TreCode::Q0104,
                format!("write {}: {e}", dest.display()),
            )]
        })?;
    }
    write_atomic(&out_dir.join("tre-manifest.json"), manifest_json.as_bytes())
        .map_err(|e| vec![TreError::from_code(TreCode::Q0104, e.to_string())])?;

    // One file pins the SSR routes, manifest and browser assets to the same build.
    let encoded = serde_json::to_vec(&release)
        .map_err(|e| vec![TreError::from_code(TreCode::Q0104, e.to_string())])?;
    write_release(out_dir, &encoded)
        .map_err(|e| vec![TreError::from_code(TreCode::Q0104, e.to_string())])?;

    if typegen {
        typegen::sync_route_types_from_modules(src_root, &plan.routes);
    }
    Ok(release.bundle)
}

fn persist_asset(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    fs::create_dir_all(path.parent().expect("asset parent"))?;
    // Publish complete bytes atomically, even while a previous release is serving this directory.
    write_atomic(path, bytes)
}

fn write_release(out_dir: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write_atomic(&out_dir.join("tre-release.json"), bytes)
}

fn write_atomic(destination: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_FILE: AtomicU64 = AtomicU64::new(0);

    let (path, mut file) = loop {
        let sequence = NEXT_FILE.fetch_add(1, Ordering::Relaxed);
        let path = destination.with_file_name(format!(".tre-write-{}-{sequence}.tmp", std::process::id()));
        match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => break (path, file),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let result = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = result.and_then(|()| fs::rename(&path, destination));
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
}

/// Generates markdown documentation files for every [`TreCode`] in `docs_dir`.
pub fn generate_error_docs(docs_dir: &Path) -> Result<usize, String> {
    fs::create_dir_all(docs_dir).map_err(|e| e.to_string())?;
    let mut index = String::from("# Tre Framework Error Code Index (`TRE-Qxxxx`)\n\n| Code | HTTP | Title |\n|---|---|---|\n");
    for &code in TreCode::ALL {
        let (why, fix) = code.docs();
        let page = format!(
            "# {code} — {}\n\n- **HTTP Status:** {}\n\n## Cause\n\n{why}\n\n## How to Fix\n\n{fix}\n",
            code.title(),
            code.default_status()
        );
        fs::write(docs_dir.join(format!("{code}.md")), page).map_err(|e| e.to_string())?;
        index.push_str(&format!(
            "| [`{code}`](./{code}.md) | {} | {} |\n",
            code.default_status(),
            code.title()
        ));
    }
    fs::write(docs_dir.join("README.md"), index).map_err(|e| e.to_string())?;
    Ok(TreCode::ALL.len())
}

/// Looks up documentation for a `TRE-Qxxxx` code.
pub fn explain_code(raw: &str) -> Option<String> {
    let code = TreCode::parse(raw)?;
    let (why, fix) = code.docs();
    Some(format!(
        "[{}] {} (HTTP {})\n  why: {}\n  fix: {}",
        code,
        code.title(),
        code.default_status(),
        why,
        fix
    ))
}

const LEGACY_KERNEL_PATH: &str = "/_tre/kernel.js";
const BASE_RELEASE_VERSION: u32 = 5;
const RELEASE_VERSION: u32 = 6;
const FULL_RENDER_QUERY: &str = "__tre_render";
const DEFERRED_TIMEOUT: Duration = Duration::from_secs(2);
const POSTGRES_REQUEST_BUDGET: Duration = Duration::from_secs(1);

fn legacy_kernel_path() -> String {
    LEGACY_KERNEL_PATH.to_owned()
}

#[derive(Default)]
struct PageOptions {
    head: String,
    head_gzip: Option<gzip_head::PreparedHead>,
    render_capacity: usize,
    link: String,
    interactive: bool,
    uses_flash: bool,
    deferred_slots: BTreeMap<String, u32>,
    static_body: Option<Vec<u8>>,
    static_gzip: Option<Vec<u8>>,
    static_etag: Option<String>,
    static_gzip_etag: Option<String>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ProjectGeneration {
    version: u32,
    bundle: BundleArtifact,
    pages: BTreeMap<String, Option<AotComponent>>,
    #[serde(default = "legacy_kernel_path")]
    kernel_path: String,
    #[serde(default)]
    js_loaders: BTreeMap<String, String>,
    #[serde(default)]
    js_actions: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    js_stream_loaders: BTreeMap<String, BTreeMap<String, String>>,
    #[serde(default)]
    mcp_tools: BTreeMap<String, Vec<tre_compiler::CompiledMcpTool>>,
    #[serde(skip)]
    options: BTreeMap<String, PageOptions>,
    #[serde(skip)]
    asset_gzips: BTreeMap<String, Vec<u8>>,
    #[serde(skip)]
    asset_etags: BTreeMap<String, String>,
    #[serde(skip)]
    dev_handlers: BTreeMap<String, dev_indicator::HandlerSource>,
}

impl ProjectGeneration {
    fn prepare(plan: &RoutePlan, version_assets: bool, delivery: StyleDelivery, indicator: bool) -> Result<Self, Vec<TreError>> {
        let mut bundle = bundle_routes(&plan.routes, BundleOptions::default());
        bundle.manifest.live_regions = live_regions::metadata(plan.routes.iter().filter_map(|route| {
            Some((route.route_pattern.as_str(), route.output.aot_components.first()?))
        })).map_err(|error| vec![error])?;
        if version_assets {
            plan_inline_styles(&mut bundle, delivery);
        }
        if !bundle.assets.contains_key(LEGACY_KERNEL_PATH) {
            return Err(vec![TreError::from_code(TreCode::Q0104, "browser kernel failed to compile")]);
        }
        if bundle.assets.get("/_tre/enhance.js").is_some_and(Vec::is_empty) {
            return Err(vec![TreError::from_code(TreCode::Q0104, "browser enhancement failed to compile")]);
        }
        if bundle.assets.get("/_tre/regions.js").is_some_and(Vec::is_empty) {
            return Err(vec![TreError::from_code(TreCode::Q0401, "live region browser script failed to compile")]);
        }
        if bundle.assets.get("/_tre/headless.js").is_some_and(Vec::is_empty) {
            return Err(vec![TreError::from_code(TreCode::Q0104, "headless enhancement failed to compile")]);
        }
        if bundle.assets.get("/_tre/islands.js").is_some_and(Vec::is_empty) {
            return Err(vec![TreError::from_code(TreCode::Q0104, "client island loader failed to compile")]);
        }
        let kernel_path = if version_assets {
            version_release_assets_for_routes(&mut bundle).map_err(|error| vec![error])?
        } else {
            legacy_kernel_path()
        };
        let mut pages = BTreeMap::new();
        let mut js_loaders = BTreeMap::new();
        let mut js_actions = BTreeMap::new();
        let mut js_stream_loaders = BTreeMap::new();
        let mut mcp_tools = BTreeMap::new();
        for module in &plan.routes {
            pages.insert(module.route_pattern.clone(), module.output.aot_components.first().cloned());
            if let Some(loader) = &module.output.js_loader {
                js_loaders.insert(module.route_pattern.clone(), loader.clone());
            }
            if let Some(action) = &module.output.js_action {
                js_actions.insert(module.route_pattern.clone(), action.clone());
            }
            if !module.output.js_stream_loaders.is_empty() {
                js_stream_loaders.insert(module.route_pattern.clone(), module.output.js_stream_loaders.clone());
            }
            if !module.output.mcp_tools.is_empty() {
                mcp_tools.insert(module.route_pattern.clone(), module.output.mcp_tools.clone());
            }
        }
        let mut generation = Self {
            version: if version_assets { BASE_RELEASE_VERSION } else { 1 },
            bundle,
            pages,
            kernel_path,
            js_loaders,
            js_actions,
            js_stream_loaders,
            mcp_tools,
            options: BTreeMap::new(),
            asset_gzips: BTreeMap::new(),
            asset_etags: BTreeMap::new(),
            dev_handlers: plan.dev_handlers.clone(),
        };
        if version_assets && (generation.has_session_routes() || generation.uses_params_runtime()) {
            generation.version = RELEASE_VERSION;
        }
        generation.prepare_page_options(indicator).map_err(|error| vec![error])?;
        generation.prepare_static_pages().map_err(|error| vec![error])?;
        Ok(generation)
    }

    fn has_session_routes(&self) -> bool {
        self.bundle.manifest.routes.values().any(|route| route.session.is_some())
    }

    fn uses_params_runtime(&self) -> bool {
        self.js_loaders.values().chain(self.js_actions.values())
            .chain(self.js_stream_loaders.values().flat_map(|handlers| handlers.values()))
            .chain(self.mcp_tools.values().flatten().filter_map(|tool| tool.handler_js.as_ref()))
            .any(|source| source.contains("__treParams"))
    }

    fn enhance_path(&self) -> Option<String> {
        self.kernel_sibling("enhance.js")
    }

    fn kernel_sibling(&self, name: &str) -> Option<String> {
        let dir = self.kernel_path.rsplit_once('/')?.0;
        let path = format!("{dir}/{name}");
        self.bundle.assets.contains_key(&path).then_some(path)
    }

    fn prepare_page_options(&mut self, indicator: bool) -> Result<(), TreError> {
        validate_inline_styles(&self.bundle)?;
        self.asset_gzips.clear();
        self.asset_etags.clear();
        for (path, bytes) in &self.bundle.assets {
            self.asset_etags.insert(path.clone(), weak_or_strong_etag(bytes));
            if path.ends_with(".js") || path.ends_with(".css") {
                let gz = gzip_bytes(bytes);
                if gz.len() < bytes.len() {
                    self.asset_gzips.insert(path.clone(), gz);
                }
            }
        }
        let enhance = self.enhance_path();
        let dev_identity = (enhance.is_some() && self.kernel_path == LEGACY_KERNEL_PATH).then(|| {
            let identity: String = self.asset_etags.values().map(String::as_str).collect();
            weak_or_strong_etag(identity.as_bytes()).trim_matches('"').to_owned()
        });
        self.options = self.bundle.manifest.routes.iter().map(|(pattern, route)| {
            let page = self.pages.get(pattern).and_then(Option::as_ref);
            let deferred_slots = match_deferred_loaders(page, self.js_stream_loaders.get(pattern))?;
            if !deferred_slots.is_empty() && self.kernel_sibling("stream.js").is_none() {
                return Err(TreError::from_code(TreCode::Q0104, format!("release route `{pattern}` is missing the streaming browser asset")));
            }
            let modules: BTreeMap<_, _> = route.qrl_ids.iter().filter_map(|id| {
                let chunk = self.bundle.manifest.chunks.get(id)?;
                chunk.is_interactive.then_some((id, (&chunk.path, &chunk.symbol)))
            }).collect();
            let interactive = !modules.is_empty();
            let hints: Vec<_> = self.bundle.manifest.critical_hints_for(pattern, usize::MAX)
                .into_iter()
                .filter(|path| modules.values().any(|(asset, _)| asset.as_str() == *path))
                .take(4)
                .collect();
            let mut head_extra = if self.version >= 3 && interactive {
                let registry = serde_json::to_string(&modules)
                    .map_err(|error| TreError::from_code(TreCode::Q0104, error.to_string()))?
                    .replace('<', "\\u003c");
                format!(r#"<script type="application/json" id="{PAGE_QRL_REGISTRY_ID}">{registry}</script>"#)
            } else {
                String::new()
            };
            if indicator {
                head_extra.push_str(dev_indicator::SCRIPT);
            }
            if let Some(enhance_url) = &enhance {
                let identity = dev_identity.as_deref().unwrap_or(self.kernel_path.as_str());
                head_extra.push_str(&format!(r#"<meta name="tre-release" content="{identity}">"#));
                if !route.live_topics.is_empty()
                    || page.is_some_and(|page| aot_uses_enhance(std::slice::from_ref(page)))
                {
                    head_extra.push_str(&format!(
                        r#"<script type="module">import*as tre from"{enhance_url}";(tre.bootEnhancement||tre.bootLive)(document);</script>"#
                    ));
                }
            }
            if page.is_some_and(|page| aot_uses_headless(std::slice::from_ref(page))) {
                let headless_url = self.kernel_sibling("headless.js").ok_or_else(|| {
                    TreError::from_code(TreCode::Q0104, format!("release route `{pattern}` is missing the headless asset"))
                })?;
                head_extra.push_str(&format!(r#"<script type="module" data-tre-headless-runtime src="{headless_url}"></script>"#));
            }
            if let Some(url) = self.kernel_sibling("islands.js").filter(|_| {
                page.is_some_and(|page| aot_uses_islands(std::slice::from_ref(page)))
            }) {
                head_extra.push_str(&format!(r#"<script type="module" data-tre-island-runtime src="{url}"></script>"#));
            }
            let mut regions = self.bundle.manifest.live_regions.iter().filter(|region| region.route == *pattern).peekable();
            if regions.peek().is_some() {
                let url = self.kernel_sibling("regions.js").ok_or_else(|| {
                    TreError::from_code(TreCode::Q0401, format!("release route `{pattern}` is missing the live region asset"))
                })?;
                head_extra.push_str(&format!(r#"<script type="module" data-tre-live-runtime src="{url}"></script>"#));
                if let Some(refresh) = regions.filter_map(|region| region.fallback_refresh).min() {
                    head_extra.push_str(&format!(r#"<noscript><meta http-equiv="refresh" content="{refresh}"></noscript>"#));
                }
            }
            let mut inline_bytes = 0;
            for stylesheet in &route.stylesheets {
                if route.inline_styles.iter().any(|item| &item.path == stylesheet) {
                    // Build/startup validated the exact text and CSP digest;
                    // no CSS parsing, hashing, or escaping on the request path.
                    let css = inline_css_text(&self.bundle.assets[stylesheet]).expect("validated inline stylesheet");
                    head_extra.push_str(&format!(r#"<style data-tre-style="{stylesheet}">"#));
                    head_extra.push_str(css);
                    head_extra.push_str("</style>");
                    inline_bytes += css.len();
                } else {
                    head_extra.push_str(&format!(r#"<link rel="stylesheet" href="{stylesheet}" data-tre-style>"#));
                }
            }
            let mut head = HtmlWriter::new();
            head.doctype_head("Tre", &hints, &head_extra);
            let link = hints.iter().map(|path| format!("<{path}>; rel=modulepreload"))
                .collect::<Vec<_>>().join(", ");
            let head_gzip = (route.has_loader && !route.has_action && deferred_slots.is_empty() && inline_bytes != 0)
                .then(|| gzip_head::prepare(head.as_str())).flatten();
            Ok((pattern.clone(), PageOptions { head: head.as_str().to_owned(), head_gzip, render_capacity: 4096 + inline_bytes, link, interactive, deferred_slots,
                uses_flash: page.is_some_and(|page| aot_uses_flash(std::slice::from_ref(page))),
                ..Default::default() }))
        }).collect::<Result<_, TreError>>()?;
        Ok(())
    }

    fn prepare_static_pages(&mut self) -> Result<(), TreError> {
        const MIN_GZIP_HTML_BYTES: usize = 1400;
        for (pattern, route) in &self.bundle.manifest.routes {
            if route.session.is_some() || route.has_loader || route.has_action || self.js_stream_loaders.contains_key(pattern) || self.uses_flash(pattern) {
                continue;
            }
            let bytes = self.render(pattern, &AotRenderContext::default(), 200)?.body_bytes().to_vec();
            let etag = weak_or_strong_etag(&bytes);
            let gz = (bytes.len() >= MIN_GZIP_HTML_BYTES)
                .then(|| gzip_bytes(&bytes))
                .filter(|g| g.len() < bytes.len());
            let opts = self.options.get_mut(pattern).expect("page options");
            opts.static_gzip_etag = gz.as_deref().map(weak_or_strong_etag);
            opts.static_gzip = gz;
            opts.static_etag = Some(etag);
            opts.static_body = Some(bytes);
        }
        Ok(())
    }

    fn uses_flash(&self, pattern: &str) -> bool {
        self.options.get(pattern).is_some_and(|options| options.uses_flash)
    }

    fn render(&self, pattern: &str, context: &AotRenderContext, status: u16) -> Result<Response, TreError> {
        self.render_inner(pattern, context, status, None, false, None)
    }

    fn render_for_request<S>(
        &self, req: &Req<S>, pattern: &str, context: &AotRenderContext, status: u16,
    ) -> Result<Response, TreError> {
        let if_none_match = req.header_str("if-none-match");
        let session = req.extension::<session::Session>();
        let mut personalized;
        let context = if let Some(session) = session {
            personalized = context.clone();
            session.populate(&mut personalized);
            &personalized
        } else {
            context
        };
        let accepts_gzip = self.bundle.manifest.routes[pattern].session.is_none() && header_accepts_gzip(req);
        let gzip_profile = req.extension::<Rc<route_profile::RouteProfile>>().map(|profile| &profile.gzip_encode);
        self.render_inner(pattern, context, status, if_none_match, accepts_gzip, gzip_profile)
    }

    fn render_inner(
        &self,
        pattern: &str,
        context: &AotRenderContext,
        status: u16,
        if_none_match: Option<&str>,
        accepts_gzip: bool,
        gzip_profile: Option<&std::cell::Cell<route_profile::Timing>>,
    ) -> Result<Response, TreError> {
        let missing = || TreError::from_code(TreCode::Q0301, format!("no route matched `{pattern}`"));
        let page = self.pages.get(pattern).ok_or_else(missing)?;
        let options = self.options.get(pattern).ok_or_else(missing)?;
        let route = &self.bundle.manifest.routes[pattern];
        let cache = if route.has_loader || route.has_action || !options.deferred_slots.is_empty() || self.uses_flash(pattern) { "no-store" } else { "no-cache" };
        if options.static_body.is_some() {
            return Ok(static_page_response(options, status, if_none_match, accepts_gzip));
        }

        let mut response = page_response(status, cache, options);

        let mut writer = HtmlWriter::with_capacity(options.render_capacity);
        writer.push_raw(&options.head);
        if let Some(component) = page {
            render_aot_component(component, &ContainerId::new("root"), context, &mut writer)?;
        } else {
            writer.push_raw("<main>Tre Route Ready</main>");
        }
        writer.end_document(options.interactive.then_some(self.kernel_path.as_str()));
        if !options.deferred_slots.is_empty() {
            response = response.header("vary", "x-tre-partial");
        }
        let body = writer.into_bytes();
        if status == 200 && accepts_gzip {
            if let Some(head) = &options.head_gzip {
                if let Some(encoded) = route_profile::measure_sync(gzip_profile, ||
                    gzip_head::encode(head, &body))
                {
                    return Ok(response.header("vary", "accept-encoding")
                        .header("content-encoding", "gzip").body(encoded));
                }
            }
        }
        Ok(response.body(body))
    }

    fn render_stream(
        &self, route: &str, ctx: &AotRenderContext, full_url: &str, tasks: Vec<SuspenseTask>,
    ) -> Result<Response, TreError> {
        let options = &self.options[route];
        let page = self.pages[route].as_ref().expect("validated stream page");
        let script = self.kernel_sibling("stream.js").expect("validated stream asset");
        let mut shell = HtmlWriter::with_capacity(options.render_capacity);
        shell.push_raw(&options.head);
        shell.push_raw("<script async src=\"");
        shell.push_text(&script);
        shell.push_raw("\"></script>");
        render_aot_component(page, &ContainerId::new("root"), ctx, &mut shell)?;
        shell.push_raw("<p data-tre-stream-fallback><a href=\"");
        shell.push_text(full_url);
        shell.push_raw("\">View full page</a></p>");
        let mut suffix = HtmlWriter::new();
        suffix.end_document(options.interactive.then_some(self.kernel_path.as_str()));
        let response = page_response(200, "no-store", options)
            .header("vary", "x-tre-partial")
            .header("x-accel-buffering", "no");
        Ok(render_deferred_response(response, SsrPageSpec {
            shell_prefix: shell.into_bytes(),
            shell_suffix: suffix.into_bytes(),
            preload_links: Vec::new(),
            suspense_tasks: tasks,
            heartbeat: Some(Duration::from_millis(250)),
        }))
    }

}

fn static_page_response(options: &PageOptions, status: u16, if_none_match: Option<&str>, gzip: bool) -> Response {
    let gzipped = options.static_gzip.as_ref().filter(|_| gzip);
    let etag = if gzipped.is_some() { &options.static_gzip_etag } else { &options.static_etag };
    let etag = etag.as_deref().expect("prepared static page ETag");
    if status == 200 && if_none_match.is_some_and(|value| etag_matches(value, etag)) {
        let response = Response::new(304)
            .header("etag", etag)
            .header("cache-control", "no-cache")
            .header("vary", "accept-encoding");
        return if options.link.is_empty() { response } else { response.header("link", &options.link) };
    }
    let response = page_response(status, "no-cache", options)
        .header("etag", etag)
        .header("vary", "accept-encoding");
    if let Some(bytes) = gzipped {
        return response.header("content-encoding", "gzip").body(bytes.clone());
    }
    response.body(options.static_body.as_ref().expect("prepared static page body").clone())
}

fn match_deferred_loaders(
    page: Option<&AotComponent>, loaders: Option<&BTreeMap<String, String>>,
) -> Result<BTreeMap<String, u32>, TreError> {
    let slots = page.map(AotComponent::deferred_slots).transpose()?.unwrap_or_default();
    if slots.len() != loaders.map_or(0, BTreeMap::len) || slots.keys().any(|name| {
        loaders.and_then(|handlers| handlers.get(*name)).is_none_or(|code| code.trim().is_empty())
    }) {
        return Err(TreError::from_code(TreCode::Q0104, "deferred panels and stream loaders must match"));
    }
    Ok(slots.into_iter().map(|(name, slot)| (name.to_owned(), slot)).collect())
}

fn page_response(status: u16, cache: &str, options: &PageOptions) -> Response {
    let mut response = Response::new(status)
        .header("content-type", "text/html; charset=utf-8")
        .header("cache-control", cache)
        .header("x-content-type-options", "nosniff")
        .header("x-frame-options", "SAMEORIGIN")
        .header("referrer-policy", "strict-origin-when-cross-origin");
    if !options.link.is_empty() {
        response = response.header("link", &options.link);
    }
    response
}

fn weak_or_strong_etag(bytes: &[u8]) -> String {
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0x1000_0000_01b3;
    for &b in bytes {
        h1 ^= u64::from(b);
        h1 = h1.wrapping_mul(0x0100_0000_01b3);
        h2 = h2.wrapping_mul(31).wrapping_add(u64::from(b));
    }
    format!("\"{:016x}{:016x}\"", h1, h2)
}

fn etag_matches(header: &str, expected: &str) -> bool {
    header.split(',').any(|part| {
        let token = part.trim();
        token == "*" || token == expected || token.strip_prefix("W/") == Some(expected)
    })
}

fn header_accepts_gzip<S>(req: &Req<S>) -> bool {
    req.header_str("accept-encoding")
        .is_some_and(|value| {
            let mut wildcard = false;
            for encoding in value.split(',') {
                let mut fields = encoding.split(';');
                let name = fields.next().unwrap_or_default().trim();
                let accepted = fields.find_map(|field| {
                    let (name, value) = field.split_once('=')?;
                    name.trim().eq_ignore_ascii_case("q").then(|| {
                        value.trim().parse::<f32>().is_ok_and(|q| q > 0.0 && q <= 1.0)
                    })
                }).unwrap_or(true);
                if name.eq_ignore_ascii_case("gzip") {
                    return accepted;
                }
                if name == "*" {
                    wildcard = accepted;
                }
            }
            wildcard
        })
}

/// Native handlers for the loader and action capabilities declared by a release.
pub trait ReleaseApp: Sized + 'static {
    fn has_loader(_route: &str) -> bool { false }
    fn has_action(_route: &str) -> bool { false }

    fn ready(&self) -> impl std::future::Future<Output = bool> { async { true } }

    #[doc(hidden)]
    fn session_database(&self) -> Option<&tre_router::postgres::Pool> { None }

    fn load(
        &self, _req: &Req<ReleaseState<Self>>, _route: &str,
    ) -> impl std::future::Future<Output = Result<AotRenderContext, TreError>> {
        async { Ok(AotRenderContext::default()) }
    }

    fn submit(
        &self, _req: &Req<ReleaseState<Self>>, route: &str, _fields: tre_router::FormFields,
    ) -> impl std::future::Future<Output = Result<Response, TreError>> {
        async move { Err(TreError::from_code(TreCode::Q0301, format!("no action for `{route}`"))) }
    }

    #[doc(hidden)]
    fn call_mcp_tool(
        &self, _name: &str, _route: &str, _args: Value, _live: &LiveBroker,
    ) -> impl std::future::Future<Output = Result<Value, TreError>> {
        async { Err(TreError::from_code(TreCode::Q0501, "no release MCP handler")) }
    }

    #[doc(hidden)]
    fn load_public_region(
        &self, _route: &str, _live: &LiveBroker,
    ) -> impl std::future::Future<Output = Result<AotRenderContext, TreError>> {
        async { Ok(AotRenderContext::default()) }
    }

    #[doc(hidden)]
    fn load_deferred(
        &self, _key: &str, _context: &str, _live: &LiveBroker,
    ) -> impl std::future::Future<Output = Result<AotRenderContext, TreError>> {
        async { Err(TreError::from_code(TreCode::Q0202, "no deferred loader")) }
    }
}

impl ReleaseApp for () {}

pub struct ReleaseState<A> {
    release: Arc<ProjectGeneration>,
    asset_root: Arc<PathBuf>,
    live: LiveBroker,
    app: Rc<A>,
    profile_routes: bool,
    media_mounts: Arc<Vec<tre_router::media::MediaMountConfig>>,
    security_headers: Arc<Option<tre_router::middleware::SecurityHeaders>>,
}

impl<A> ReleaseState<A> {
    pub fn render_page(&self, route: &str, context: &AotRenderContext, status: u16) -> Result<Response, TreError> {
        let res = self.release.render(route, context, status)?;
        Ok(match self.security_headers.as_ref() {
            Some(sec) => sec.apply(res),
            None => res,
        })
    }

    pub async fn publish_live(&self, topic: &str, value: SnapshotValue) {
        let _ = self.live.publish(topic, value).await;
    }
}

pub fn run_release_server(out_dir: &Path, http_addr: &str) -> std::io::Result<()> {
    let release = load_release_file(out_dir)?;
    let session_routes = release.has_session_routes();
    let require_db = session_routes || std::env::var("TRE_REQUIRE_DATABASE").as_deref() == Ok("1");
    match std::env::var("TRE_DATABASE_URL") {
        Ok(url) if !url.trim().is_empty() => {
            tre_router::postgres::Config::from_url(&url).map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid TRE_DATABASE_URL")
            })?;
        }
        _ if require_db => return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput,
            if session_routes { "session routes require TRE_DATABASE_URL" }
            else { "TRE_REQUIRE_DATABASE=1 requires TRE_DATABASE_URL" })),
        _ => {}
    }
    let has_mcp_handlers = !release.mcp_tools.is_empty() && std::env::var_os("TRE_MCP_ADDR").is_some();
    if require_db || !release.js_loaders.is_empty() || !release.js_actions.is_empty() || !release.js_stream_loaders.is_empty() || has_mcp_handlers {
        let js_release = release.clone();
        return run_release_server_inner(release, out_dir, http_addr, true, move || {
            JsReleaseApp::new(&js_release)
        });
    }
    run_release_server_inner(release, out_dir, http_addr, false, || ())
}

/// Loads a compiled release and binds application handlers with worker-local state.
pub fn run_release_server_with<A: ReleaseApp>(
    out_dir: &Path,
    http_addr: &str,
    new_worker_app: impl Fn() -> A + Send + Sync + 'static,
) -> std::io::Result<()> {
    let release = load_release_file(out_dir)?;
    run_release_server_inner(release, out_dir, http_addr, false, new_worker_app)
}

fn load_release_file(out_dir: &Path) -> std::io::Result<ProjectGeneration> {
    let invalid = |message| std::io::Error::new(std::io::ErrorKind::InvalidData, message);
    let path = out_dir.join("tre-release.json");
    let mut release: ProjectGeneration = serde_json::from_slice(&fs::read(&path)?)
        .map_err(|error| invalid(format!("malformed Tre release `{}`: {error}", path.display())))?;
    if !(1..=RELEASE_VERSION).contains(&release.version) {
        return Err(invalid(format!("unsupported Tre release version {} (expected 1–{RELEASE_VERSION})", release.version)));
    }
    if release.version >= 2
        && (!versioned_asset(&release.kernel_path) || !release.kernel_path.ends_with("/kernel.js"))
    {
        return Err(invalid("malformed Tre release: invalid versioned kernel path".to_owned()));
    }
    if release.version == 1 {
        // Older manifests did not store the interactive flag.
        for chunk in release.bundle.manifest.chunks.values_mut() {
            chunk.is_interactive |= !chunk.symbol.contains("_component$");
        }
    }
    if !release.bundle.assets.contains_key(&release.kernel_path) {
        return Err(invalid(format!("malformed Tre release: missing kernel `{}`", release.kernel_path)));
    }
    if release.version < 5 && release.bundle.manifest.routes.values().any(|route| !route.inline_styles.is_empty()) {
        return Err(invalid("inline stylesheet plans require Tre release version 5".to_owned()));
    }
    if !release.js_stream_loaders.is_empty() && release.version < 4 {
        return Err(invalid("deferred loaders require Tre release version 4".to_owned()));
    }
    Ok(release)
}

fn run_release_server_inner<A: ReleaseApp>(
    mut release: ProjectGeneration,
    out_dir: &Path,
    http_addr: &str,
    allow_js_handlers: bool,
    new_worker_app: impl Fn() -> A + Send + Sync + 'static,
) -> std::io::Result<()> {
    let invalid = |message| std::io::Error::new(std::io::ErrorKind::InvalidData, message);
    if !release.js_stream_loaders.is_empty() && (!allow_js_handlers || release.js_stream_loaders.keys().any(|route| {
        !release.bundle.manifest.routes.contains_key(route)
    })) {
        return Err(invalid("release contains unbound deferred loaders".to_owned()));
    }
    if release.version < RELEASE_VERSION && (release.has_session_routes() || release.uses_params_runtime()) {
        return Err(invalid("Auth and Params require release format 6 or newer".to_owned()));
    }
    let mut shapes = BTreeMap::new();
    for (route, meta) in &release.bundle.manifest.routes {
        if !route.starts_with('/') || route == "/_tre" || route.starts_with("/_tre/")
            || meta.pattern != *route || !release.pages.contains_key(route)
            || shapes.insert(route_shape(route), route).is_some()
        {
            return Err(invalid(format!("invalid or conflicting release route `{route}`")));
        }
        let loader_bound = !meta.has_loader || A::has_loader(route) || (allow_js_handlers && release.js_loaders.contains_key(route));
        let action_bound = !meta.has_action || meta.session.is_some_and(session::built_in_action) || A::has_action(route) || (allow_js_handlers && release.js_actions.contains_key(route));
        if !loader_bound || !action_bound {
            return Err(invalid(format!("release route `{route}` has an unbound loader or action")));
        }
        for stylesheet in &meta.stylesheets {
            if !versioned_asset(stylesheet) || !stylesheet.ends_with(".css")
                || !release.bundle.assets.contains_key(stylesheet)
            {
                return Err(invalid(format!("malformed Tre release: missing or invalid stylesheet `{stylesheet}`")));
            }
        }
        for qid in &meta.qrl_ids {
            let Some(chunk) = release.bundle.manifest.chunks.get(qid) else {
                return Err(invalid(format!("malformed Tre release: route `{route}` references missing chunk `{qid}`")));
            };
            if !release.bundle.assets.contains_key(&chunk.path) {
                return Err(invalid(format!("malformed Tre release: missing asset `{}`", chunk.path)));
            }
        }
    }
    if release.bundle.manifest.routes.len() != release.pages.len() {
        return Err(invalid("release pages and manifest routes differ".to_owned()));
    }
    let regions = live_regions::metadata(release.pages.iter().filter_map(|(path, page)| {
        Some((path.as_str(), page.as_ref()?))
    })).map_err(|error| invalid(error.explain()))?;
    let pin_cfg = pin::find_pin(out_dir);
    let media_mounts = pin_cfg
        .as_ref()
        .map(|p| p.media_mounts.clone())
        .unwrap_or_default();
    let security_headers = Arc::new(pin_cfg.as_ref().and_then(|p| p.security.as_ref()).filter(|s| s.enabled).map(|s| {
        let mut h = tre_router::middleware::SecurityHeaders::default();
        if let Some(csp) = &s.csp {
            h.csp = csp.clone();
        }
        h.hsts_max_age_secs = s.hsts_max_age_secs;
        h
    }));
    if !media_mounts.is_empty() {
        let route_patterns: Vec<&str> = release
            .bundle
            .manifest
            .routes
            .keys()
            .map(String::as_str)
            .collect();
        tre_router::media::validate_mounts(&media_mounts, &route_patterns)
            .map_err(invalid)?;
    }
    let media_mounts = Arc::new(media_mounts);
    validate_session_routes(release.bundle.manifest.routes.iter().map(|(pattern, route)| {
        (pattern.as_str(), route.session, release.mcp_tools.contains_key(pattern))
    })).map_err(|error| invalid(error.explain()))?;
    reject_private_regions(&regions, |pattern| release.bundle.manifest.routes[pattern].session.is_some())
        .map_err(|error| invalid(error.explain()))?;
    if regions != release.bundle.manifest.live_regions {
        return Err(invalid("release live region metadata differs from the compiled pages".to_owned()));
    }
    let (region_limit, pg_bridge) = live_regions::configuration()?;
    let (region_hub, region_rx) = RegionHub::new(region_limit, &regions);
    let region_rx = Mutex::new(Some(region_rx));
    release.prepare_page_options(false).map_err(|error| invalid(error.explain()))?;
    release.prepare_static_pages().map_err(|error| invalid(error.explain()))?;
    let release = Arc::new(release);
    let asset_root = Arc::new(out_dir.canonicalize()?);
    let addr = http_addr.to_owned();
    let live_hub = LiveHub::new();
    let mut builder = giong::Builder::new()
        .shutdown_on_signals(true)
        .shutdown_grace(Duration::from_secs(8));
    if let Ok(value) = std::env::var("TRE_WORKERS") {
        let workers = value.parse::<std::num::NonZeroUsize>().map_err(std::io::Error::other)?;
        builder = builder.workers(workers.get());
    }
    let spin_us = std::env::var("TRE_SPIN_BEFORE_PARK_US").ok().map(|value| {
        value.parse::<u64>().ok().filter(|&us| us <= 200)
            .ok_or_else(|| invalid("TRE_SPIN_BEFORE_PARK_US must be an integer from 0 to 200".into()))
    }).transpose()?.unwrap_or(0);
    if spin_us != 0 {
        builder = builder.spin_before_park(Duration::from_micros(spin_us));
    }
    let rt = builder.build()?;
    let worker_count = rt.handle().workers();
    let mut mcp_rxs = Vec::new();
    let _mcp = if let Some(mcp_addr) = std::env::var_os("TRE_MCP_ADDR") {
        let mcp_addr = mcp_addr.into_string().map_err(|_| invalid("invalid TRE_MCP_ADDR".to_owned()))?;
        let token = std::env::var("TRE_MCP_TOKEN").map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "TRE_MCP_ADDR requires TRE_MCP_TOKEN")
        })?;
        let telemetry = TreTelemetryHub::new();
        telemetry.set_manifest(release.bundle.manifest.clone());
        let mut config = TreMcpConfig::tcp(mcp_addr, telemetry, live_hub.clone())
            .token(token)
            .runtime(rt.handle());
        if !release.mcp_tools.is_empty() {
            if !allow_js_handlers {
                return Err(invalid("release has unbound TypeScript MCP tools".to_owned()));
            }
            for route in release.mcp_tools.keys() {
                if !release.bundle.manifest.routes.contains_key(route) {
                    return Err(invalid(format!("unknown release MCP route `{route}`")));
                }
            }
            let (bound, rxs) = bind_mcp_route_tools(config, &release.mcp_tools, worker_count, false)
                .map_err(|error| invalid(error.explain()))?;
            config = bound;
            mcp_rxs = rxs;
        }
        let server = config.start().map_err(|error| std::io::Error::other(error.explain()))?;
        eprintln!("[tre serve] MCP listening on {}", server.url());
        Some(server)
    } else {
        None
    };
    let mcp_rxs: Vec<Mutex<Option<BoundedReceiver<ReleaseMcpRequest>>>> = mcp_rxs
        .into_iter()
        .map(|rx| Mutex::new(Some(rx)))
        .collect();
    let profile_routes = std::env::var("TRE_PROFILE_ROUTES").as_deref() == Ok("1");
    rt.run(move |worker| {
        let release = release.clone();
        let asset_root = asset_root.clone();
        let app = Rc::new(new_worker_app());
        let addr = addr.clone();
        let hub = live_hub.clone();
        let regions = region_hub.clone();
        let region_rx = if worker == 0 { region_rx.lock().unwrap().take() } else { None };
        let pg_bridge = pg_bridge.clone();
        let mcp_rx = mcp_rxs.get(worker).and_then(|slot| slot.lock().unwrap().take());
        let media_mounts = media_mounts.clone();
        let security_headers = security_headers.clone();
        async move {
            let rx = hub.register_worker(64);
            let live = LiveBroker::new(hub).with_regions(regions.clone());
            live.spawn_hub_pump(rx);
            if let Some(rx) = region_rx {
                let release = release.clone();
                let app = app.clone();
                if !release.bundle.manifest.live_regions.is_empty() {
                    live_regions::listen(regions.clone(), pg_bridge);
                    live_regions::render_pump(move || Ok((release.clone(), app.clone())), live.clone(), regions, rx);
                }
            }
            if let Some(rx) = mcp_rx {
                drop(giong::spawn(giong::until_shutdown(serve_release_mcp(rx, app.clone(), live.clone()))));
            }

            let mut router = Router::new()
                .get("/_tre/health", release_health::<A>)
                .get("/_tre/ready", release_ready::<A>)
                .get("/_tre/live", release_live_sse::<A>)
                .get("/_tre/live-region", release_live_region::<A>)
                .get("/_tre/{*path}", release_asset::<A>);
            for mount in media_mounts.iter() {
                let pattern = mount.wildcard_route();
                router = router
                    .get(&pattern, release_media_mount::<A>)
                    .route("HEAD", &pattern, release_media_mount::<A>);
            }
            let app = project_routes(router, &release)
                .layer(giong_web::middleware::RequestId::new())
                .layer(giong_web::middleware::Timeout::new(Duration::from_secs(5)))
                .build(ReleaseState { release, asset_root, live, app, profile_routes, media_mounts: media_mounts.clone(), security_headers: security_headers.clone() });
            let listener = TcpListener::bind(&addr).expect("bind tre serve");
            eprintln!("[tre serve] worker={worker} driver={} listening on http://{addr} spin_us={spin_us}", giong::driver_kind());
            Server::new().max_connections(10_000usize.max(region_limit + 1024)).serve(listener, app).await;
        }
    })
}

const MCP_CALL_TIMEOUT: Duration = Duration::from_secs(5);

struct ReleaseMcpRequest {
    name: String,
    route: String,
    args: Value,
    reply: oneshot::Sender<Result<Value, String>>,
}

async fn serve_release_mcp<A: ReleaseApp>(
    mut requests: BoundedReceiver<ReleaseMcpRequest>, app: Rc<A>, live: LiveBroker,
) {
    while let Some(ReleaseMcpRequest { name, route, args, reply }) = requests.recv().await {
        if reply.is_closed() {
            continue;
        }
        let result = giong::time::timeout(MCP_CALL_TIMEOUT, app.call_mcp_tool(&name, &route, args, &live))
            .await
            .map_err(|_| "Release MCP tool timed out".to_owned())
            .and_then(|result| result.map_err(|error| error.explain()));
        let _ = reply.send(result);
    }
}

async fn serve_dev_mcp(
    mut requests: BoundedReceiver<ReleaseMcpRequest>,
    generation: Arc<Mutex<Arc<ProjectGeneration>>>,
    live: LiveBroker,
    trace: Option<dev_indicator::TraceCapture>,
    build_status: Option<Arc<Mutex<dev_indicator::BuildStatus>>>,
) {
    let mut cached: Option<(Arc<ProjectGeneration>, Rc<JsReleaseApp>)> = None;
    while let Some(ReleaseMcpRequest { name, route, args, reply }) = requests.recv().await {
        if reply.is_closed() {
            continue;
        }
        let current = generation.lock().unwrap().clone();
        if dev_indicator::MCP_TOOLS.iter().any(|(tool, _)| *tool == name) {
            let result = if args.as_object().is_some_and(|args| args.is_empty()) {
                match name.as_str() {
                    dev_indicator::TRACE_TOOL => trace.as_ref().map(|trace| trace.report(&current)),
                    dev_indicator::BUILD_TOOL => build_status.as_ref().map(|status| json!(*status.lock().unwrap())),
                    _ => None,
                }.ok_or_else(|| "Tre Dev tools are unavailable".to_owned())
            } else {
                Err("Tre Dev tools take no arguments".to_owned())
            };
            let _ = reply.send(result);
            continue;
        }
        let app = if let Some((prev, app)) = &cached {
            if Arc::ptr_eq(prev, &current) {
                app.clone()
            } else {
                match JsReleaseApp::try_new(&current) {
                    Ok(next) => {
                        let rc = Rc::new(next);
                        cached = Some((current, rc.clone()));
                        rc
                    }
                    Err(e) => {
                        let _ = reply.send(Err(e.explain()));
                        continue;
                    }
                }
            }
        } else {
            match JsReleaseApp::try_new(&current) {
                Ok(next) => {
                    let rc = Rc::new(next);
                    cached = Some((current, rc.clone()));
                    rc
                }
                Err(e) => {
                    let _ = reply.send(Err(e.explain()));
                    continue;
                }
            }
        };
        let result = giong::time::timeout(MCP_CALL_TIMEOUT, app.call_mcp_tool(&name, &route, args, &live))
            .await
            .map_err(|_| "Dev MCP tool timed out".to_owned())
            .and_then(|result| result.map_err(|error| error.explain()));
        let _ = reply.send(result);
    }
}

fn bind_mcp_route_tools(
    config: TreMcpConfig,
    mcp_tools: &BTreeMap<String, Vec<tre_compiler::CompiledMcpTool>>,
    workers: usize,
    dev_tools: bool,
) -> Result<(TreMcpConfig, Vec<BoundedReceiver<ReleaseMcpRequest>>), TreError> {
    let mut routes = BTreeMap::new();
    let mut definitions = Vec::new();
    for (route, tools) in mcp_tools {
        for tool in tools {
            if tool.handler_js.as_deref().is_none_or(|js| js.trim().is_empty()) {
                return Err(TreError::from_code(
                    TreCode::Q0501,
                    format!("route MCP tool `{}` has no runnable JS handler", tool.name),
                ));
            }
            routes.insert(tool.name.clone(), route.clone());
            definitions.push(RouteToolDef {
                name: tool.name.clone(),
                description: tool.description.clone(),
                input_schema: tool.input_schema.clone(),
            });
        }
    }
    if dev_tools {
        for (name, description) in dev_indicator::MCP_TOOLS {
            routes.insert(name.to_owned(), "/_tre".to_owned());
            definitions.push(RouteToolDef {
                name: name.to_owned(),
                description: description.to_owned(),
                input_schema: Some(json!({ "type": "object", "additionalProperties": false })),
            });
        }
    }
    let count = workers.max(1);
    let mut txs = Vec::with_capacity(count);
    let mut rxs = Vec::with_capacity(count);
    for _ in 0..count {
        let (tx, rx) = bounded(32);
        txs.push(tx);
        rxs.push(rx);
    }
    let rr = Arc::new(AtomicUsize::new(0));
    let bound = config.route_tools(definitions, move |name, args| {
        let txs = txs.clone();
        let rr = rr.clone();
        let route = routes.get(&name).cloned();
        async move {
            let route = route.ok_or_else(|| "Unknown route tool".to_owned())?;
            let idx = rr.fetch_add(1, Ordering::Relaxed) % txs.len();
            let (reply, result) = oneshot::channel();
            txs[idx]
                .try_send(ReleaseMcpRequest { name, route, args, reply })
                .map_err(|_| "Route MCP worker is busy or unavailable".to_owned())?;
            giong::time::timeout(MCP_CALL_TIMEOUT, result)
                .await
                .map_err(|_| "Route MCP tool timed out".to_owned())?
                .map_err(|_| "Route MCP worker stopped".to_owned())?
        }
    })?;
    Ok((bound, rxs))
}

fn project_routes<A: ReleaseApp>(
    mut router: Router<ReleaseState<A>>,
    release: &ProjectGeneration,
) -> Router<ReleaseState<A>> {
    for (pattern, meta) in &release.bundle.manifest.routes {
        router = if release.options[pattern].static_body.is_some() {
            router.get(pattern, release_static_page::<A>)
        } else {
            router.get(pattern, release_page::<A>)
        };
        if meta.has_action {
            router = tre_router::route_form_action(router, pattern, 4096, release_form::<A>);
        }
    }
    router.layer(DynamicPageCompression(giong_web::middleware::Compression::new().min_size(1400)))
        .layer(session::Layer)
}

// Keep static responses on their prepared encodings and representation-specific ETags.
// Dynamic routes can share Gióng's worker-local compressor.
struct DynamicPageCompression(giong_web::middleware::Compression);

impl<A: ReleaseApp> giong_web::Middleware<ReleaseState<A>> for DynamicPageCompression {
    async fn call(
        &self,
        mut req: Req<ReleaseState<A>>,
        next: giong_web::Next<'_, ReleaseState<A>>,
    ) -> Result<Response, GiongWebError> {
        if req.route().is_some_and(|route| req.state().release.bundle.manifest.routes
            .get(route).is_some_and(|route| route.session.is_some())) {
            return Ok(next.run(req).await);
        }
        let dynamic = req.route().and_then(|route| req.state().release.options.get(route))
            .is_some_and(|options| options.static_body.is_none());
        if dynamic && req.state().profile_routes && req.method() == "GET" {
            let route = req.route().expect("dynamic route pattern").to_owned();
            let has_query = req.query_string().is_some_and(|query| !query.is_empty());
            let profile = Rc::new(route_profile::RouteProfile::default());
            req.set_extension(profile.clone());
            let response = route_profile::measure(Some(&profile.total),
                giong_web::Middleware::call(&self.0, req, next)).await?;
            let gzip = response.get_header("content-encoding") == Some("gzip");
            profile.log(&route, has_query, response.status(), gzip);
            return Ok(response);
        }
        if dynamic {
            giong_web::Middleware::call(&self.0, req, next).await
        } else {
            Ok(next.run(req).await)
        }
    }
}

async fn release_health<A>(_: Req<ReleaseState<A>>) -> Result<Response, GiongWebError> {
    Ok(probe_response(true))
}

async fn release_media_mount<A>(req: Req<ReleaseState<A>>) -> Result<Response, GiongWebError> {
    Ok(serve_request_media_mount(&req, &req.state().media_mounts))
}

fn serve_request_media_mount<S>(
    req: &Req<S>,
    mounts: &[tre_router::media::MediaMountConfig],
) -> Response {
    let raw_path = req.path();
    let method = req.method();
    let range = req.header("range").and_then(|v| std::str::from_utf8(v).ok());
    let if_range = req.header("if-range").and_then(|v| std::str::from_utf8(v).ok());
    for mount in mounts {
        let prefix = mount.normalized_prefix();
        if let Some(rest) = raw_path.strip_prefix(&prefix) {
            if let Some(rel) = rest.strip_prefix('/') {
                return tre_router::media::serve_mounted_file(mount, rel, method, range, if_range);
            }
        }
    }
    Response::new(404).header("cache-control", "no-store")
}

async fn release_ready<A: ReleaseApp>(req: Req<ReleaseState<A>>) -> Result<Response, GiongWebError> {
    Ok(probe_response(req.state().app.ready().await))
}

fn probe_response(ready: bool) -> Response {
    let (status, text) = if ready { (200, "ok\n") } else { (503, "unavailable\n") };
    Response::new(status).header("content-type", "text/plain; charset=utf-8")
        .header("cache-control", "no-store").body(text)
}

#[doc(hidden)]
pub async fn postgres_ready(db: &tre_router::postgres::Pool) -> bool {
    postgres_before(postgres_deadline(), db.query("SELECT 1", &[])).await.is_ok()
}

#[doc(hidden)]
pub fn postgres_deadline() -> std::time::Instant {
    std::time::Instant::now() + POSTGRES_REQUEST_BUDGET
}

/// Bounds the complete pool operation, including checkout, dial, handshake and SQL.
/// A timed-out mutation may still commit. This path never sends it again.
#[doc(hidden)]
pub async fn postgres_before<T>(
    deadline: std::time::Instant,
    operation: impl std::future::Future<Output = Result<T, tre_router::postgres::Error>>,
) -> Result<T, TreError> {
    let timed_out = || TreError::from_code(TreCode::Q0304, "Database operation exceeded its deadline");
    let remaining = deadline.saturating_duration_since(std::time::Instant::now());
    if remaining.is_zero() {
        return Err(timed_out());
    }
    match giong::time::timeout(remaining, operation).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) if error.is_transient() => Err(TreError::from_code(TreCode::Q0304,
            "Database is temporarily unavailable")),
        Ok(Err(_)) => Err(TreError::from_code(TreCode::Q0202, "Database operation failed")),
        Err(_) => Err(timed_out()),
    }
}

async fn release_static_page<A>(req: Req<ReleaseState<A>>) -> Result<Response, GiongWebError> {
    let options = &req.state().release.options[req.route().unwrap_or(req.path())];
    let gzip = options.static_gzip.is_some() && header_accepts_gzip(&req);
    Ok(static_page_response(options, 200, req.header_str("if-none-match"), gzip))
}

async fn release_live_sse<A: ReleaseApp>(req: Req<ReleaseState<A>>) -> Result<Response, GiongWebError> {
    let raw = req.query_param::<String>("topics")?.unwrap_or_default();
    let topics: Vec<_> = raw.split(',').filter(|topic| !topic.is_empty()).map(str::to_owned).collect();
    match req.state().live.subscribe_sse_from(&topics, req.header_str("last-event-id")) {
        Ok(resp) => Ok(resp),
        Err(err) => Ok(tre_error_response(&err)),
    }
}

fn live_region_response<S>(req: &Req<S>, live: &LiveBroker) -> Result<Response, GiongWebError> {
    let topic = req.query_param::<String>("topic")?.unwrap_or_default();
    let id = req.query_param::<String>("id")?.unwrap_or_default();
    Ok(live.regions().map_or_else(|| Response::new(404), |regions| regions.subscribe(&topic, &id)))
}

async fn release_live_region<A: ReleaseApp>(req: Req<ReleaseState<A>>) -> Result<Response, GiongWebError> {
    live_region_response(&req, &req.state().live)
}

async fn release_page<A: ReleaseApp>(mut req: Req<ReleaseState<A>>) -> Result<Response, GiongWebError> {
    let issued = if req.route().is_some_and(|route| req.state().release.bundle.manifest.routes[route].session
        == Some(tre_core::manifest::SessionPolicy::Login)) && req.extension::<session::Session>().is_none() {
        let db = req.state().app.session_database().expect("session middleware requires database");
        match session::anonymous(db).await {
            Ok(fresh) => req.set_extension(fresh),
            Err(error) => return Ok(tre_error_response(&error)),
        }
        true
    } else {
        false
    };
    let state = req.state();
    let route = req.route().unwrap_or(req.path());
    let has_panels = !state.release.options[route].deferred_slots.is_empty();
    let full = has_panels && (req.header_str("x-tre-partial") == Some("1")
        || req.query_param::<String>(FULL_RENDER_QUERY)?.as_deref() == Some("full"));
    let profile = req.extension::<Rc<route_profile::RouteProfile>>();
    let result = route_profile::measure(profile.map(|p| &p.handler), async {
        let mut context = if state.release.bundle.manifest.routes[route].has_loader {
            route_profile::measure(profile.map(|p| &p.loader), state.app.load(&req, route)).await?
        } else {
            AotRenderContext::default()
        };
        let flash = state.release.uses_flash(route).then(|| flash::read(&req)).flatten();
        if let Some(message) = &flash {
            context.dynamics.insert("@tre-flash".into(), message.clone());
        }
        if has_panels {
            if let Some(session) = req.extension::<session::Session>() {
                session.populate(&mut context);
            }
            let tasks = deferred_tasks(&req, route)?;
            if !full && flash.is_none() {
                let full_url = full_render_url(req.query_string().unwrap_or_default());
                return route_profile::measure(profile.map(|p| &p.render), async {
                    state.release.render_stream(route, &context, &full_url, tasks)
                }).await;
            }
            context.deferred_html = collect_deferred_panels(tasks).await;
        }
        route_profile::measure(profile.map(|p| &p.render), async {
            let response = state.release.render_for_request(&req, route, &context, 200)?;
            Ok(if flash.is_some() { flash::clear(&req, response) } else { response })
        }).await
    }).await;
    let response = result.unwrap_or_else(|error| tre_error_response(&error));
    Ok(if issued { session::write_cookie(&req, response, req.extension::<session::Session>()) } else { response })
}

fn full_render_url(query: &str) -> String {
    let mut url = format!("?{FULL_RENDER_QUERY}=full");
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let key = pair.split_once('=').map_or(pair, |(key, _)| key);
        if percent_decode_form_component(key) != FULL_RENDER_QUERY {
            url.push('&');
            url.push_str(pair);
        }
    }
    url
}

fn deferred_key(route: &str, name: &str) -> String {
    format!("{route}#{name}")
}

fn deferred_tasks<A: ReleaseApp>(req: &Req<ReleaseState<A>>, route: &str) -> Result<Vec<SuspenseTask>, TreError> {
    let state = req.state();
    let slots = &state.release.options[route].deferred_slots;
    if slots.is_empty() {
        return Ok(Vec::new());
    }
    let request_context = Rc::new(build_js_req_ctx(req, route, None)?);
    let mut tasks = Vec::with_capacity(slots.len());
    for (name, &slot) in slots {
        let release = state.release.clone();
        let app = state.app.clone();
        let live = state.live.clone();
        let context = request_context.clone();
        let key = deferred_key(route, name);
        let route = route.to_owned();
        let task: SuspenseTask = Box::pin(async move {
            let page = release.pages[&route].as_ref().expect("validated stream page");
            let html = match giong::time::timeout(DEFERRED_TIMEOUT, app.load_deferred(&key, &context, &live)).await {
                Ok(Ok(panel)) => render_deferred_panel(page, slot, &panel).ok(),
                _ => None,
            }.unwrap_or_else(|| "<p role=\"status\">This section is temporarily unavailable.</p>".to_owned());
            SuspenseResult { slot_id: slot, html, delta: None }
        });
        tasks.push(task);
    }
    Ok(tasks)
}

async fn release_form<A: ReleaseApp>(
    req: Req<ReleaseState<A>>, mut fields: tre_router::FormFields,
) -> Result<Response, TreError> {
    use tre_core::manifest::SessionPolicy;
    let route = req.route().unwrap_or(req.path());
    let state = req.state();
    if let Some(policy) = state.release.bundle.manifest.routes[route].session {
        let current = req.extension::<session::Session>().ok_or_else(|| {
            TreError::from_code(TreCode::Q0303, "Open the form before submitting it")
        })?;
        session::check_csrf(current, &mut fields)?;
        let db = state.app.session_database().expect("session middleware requires database");
        match policy {
            SessionPolicy::Login => {
                let email = fields.get("email").map_or("", String::as_str);
                let password = fields.get("password").map_or("", String::as_str);
                if let Some(fresh) = session::login(db, current, email, password).await? {
                    return Ok(session::write_cookie(&req, session::redirect(&session::after_login()), Some(&fresh)));
                }
                let mut context = AotRenderContext::default();
                context.dynamics.insert("props.error".into(), "Email or password is incorrect.".into());
                return state.release.render_for_request(&req, route, &context, 401);
            }
            SessionPolicy::Logout => {
                session::logout(db, current).await?;
                return Ok(session::write_cookie(&req, session::redirect("/login"), None));
            }
            SessionPolicy::Required => {}
        }
    }
    state.app.submit(&req, route, fields).await
}

struct JsReleaseApp {
    isolate: Option<WorkerJsIsolate>,
    db: Option<tre_router::postgres::Pool>,
    has_loaders: std::collections::BTreeSet<String>,
    has_actions: std::collections::BTreeSet<String>,
    planned_loaders: bool,
    read_projections: BTreeMap<String, ReadProjection>,
    native_reads: BTreeMap<String, NativeRead>,
    loader_slots: loader_slots::LoaderSlots,
}

impl Clone for ProjectGeneration {
    fn clone(&self) -> Self {
        Self {
            version: self.version,
            bundle: self.bundle.clone(),
            pages: self.pages.clone(),
            kernel_path: self.kernel_path.clone(),
            js_loaders: self.js_loaders.clone(),
            js_actions: self.js_actions.clone(),
            js_stream_loaders: self.js_stream_loaders.clone(),
            mcp_tools: self.mcp_tools.clone(),
            options: BTreeMap::new(),
            asset_gzips: BTreeMap::new(),
            asset_etags: BTreeMap::new(),
            dev_handlers: self.dev_handlers.clone(),
        }
    }
}

impl JsReleaseApp {
    fn new(release: &ProjectGeneration) -> Self {
        Self::try_new(release).expect("init worker QuickJS isolate for release")
    }

    fn try_new(release: &ProjectGeneration) -> Result<Self, TreError> {
        // The optimized group has no arbitrary JS handlers sharing its globals.
        // If any loader is outside the proven subset, keep the complete release
        // on the existing Promise runner so cross-handler effects stay intact.
        let plans = if release.js_actions.is_empty() && release.js_stream_loaders.is_empty() &&
            release.mcp_tools.is_empty() && std::env::var("TRE_LOADER_PLAN").as_deref() != Ok("0") {
            release.js_loaders.iter().map(|(route, loader)| {
                tre_compiler::loader_plan::compile_read_loader(loader).map(|plan| (route.clone(), plan))
            }).collect::<Option<BTreeMap<_, _>>>().unwrap_or_default()
        } else {
            BTreeMap::new()
        };
        let isolate = if release.js_loaders.is_empty() && release.js_actions.is_empty() && release.js_stream_loaders.is_empty() && release.mcp_tools.is_empty() {
            None
        } else {
            Some(init_worker_js_isolate(release, &plans)?)
        };
        let db = match std::env::var("TRE_DATABASE_URL") {
            Ok(url) if !url.trim().is_empty() => {
                let config = tre_router::postgres::Config::from_url(&url).map_err(|_| {
                    TreError::from_code(TreCode::Q0104, "invalid TRE_DATABASE_URL")
                })?;
                let max = std::env::var("TRE_DB_POOL_PER_WORKER")
                    .ok()
                    .and_then(|v| v.parse::<usize>().ok())
                    .filter(|&n| n >= 1)
                    .unwrap_or(2);
                Some(tre_router::postgres::Pool::new(config, max))
            }
            _ if release.has_session_routes() => {
                return Err(TreError::from_code(TreCode::Q0104, "session routes require TRE_DATABASE_URL"));
            }
            _ => None,
        };
        let mut read_projections = BTreeMap::new();
        let mut native_reads = BTreeMap::new();
        let planned_loaders = !plans.is_empty();
        let use_native = std::env::var("TRE_NATIVE_READ").as_deref() != Ok("0");
        for (route, plan) in plans {
            if let Some(projection) = plan.projection {
                read_projections.insert(route.clone(), projection);
            }
            if use_native {
                if let Some(native) = plan.native {
                    native_reads.insert(route, native);
                }
            }
        }
        Ok(Self {
            isolate,
            db,
            has_loaders: release.js_loaders.keys().cloned().collect(),
            has_actions: release.js_actions.keys().cloned().collect(),
            planned_loaders,
            loader_slots: loader_slots::LoaderSlots::configured()?,
            read_projections,
            native_reads,
        })
    }
}

fn init_worker_js_isolate(release: &ProjectGeneration, plans: &BTreeMap<String, ReadLoaderPlan>) -> Result<WorkerJsIsolate, TreError> {
    let iso = WorkerJsIsolate::new(16 * 1024 * 1024, 1024 * 1024)?;
    let mut boot = String::from(
        r#"var __treLoaders = Object.create(null);
var __treActions = Object.create(null);
var __treStreams = Object.create(null);
var __treTools = Object.create(null);
var __trePlans = Object.create(null);
var __treCalls = Object.create(null);
var __treNextCall = 1;

function __treQueueOp(call, kind, payload) {
  return new Promise(function(resolve, reject) {
    var id = call.nextOp++;
    call.callbacks[id] = { resolve: resolve, reject: reject };
    call.pending.push({ id: id, kind: kind, payload: payload });
  });
}

function __treBuildCtx(ctx, call) {
  var fields = ctx.fields || {};
  ctx.form = {
    text: function(key, opts) {
      var o = opts || {};
      var v = fields[key] == null ? "" : String(fields[key]);
      if (o.trim !== false) v = v.trim();
      if (o.min != null && v.length < o.min) {
        var e = new Error("Invalid field `" + key + "`");
        e.status = 422;
        e.field = key;
        throw e;
      }
      if (o.max != null && v.length > o.max) {
        var e2 = new Error("Field `" + key + "` too long");
        e2.status = 422;
        e2.field = key;
        throw e2;
      }
      return v;
    },
    all: function() { return fields; }
  };
  ctx.redirect = function(url, status) { return { redirect: String(url), status: status || 303 }; };
  ctx.flash = function(url, message) { return { redirect: String(url), status: 303, __treFlash: String(message) }; };
  ctx.json = function(data, status) { return { __treJson: data, status: status || 200 }; };
  ctx.fail = function(status, error) { return { status: status || 422, error: String(error || "Validation failed") }; };
  ctx.pg = {
    query: function(sql, params) { return __treQueueOp(call, "pg_query", { sql: String(sql), params: params || [] }); },
    queryOne: function(sql, params) { return __treQueueOp(call, "pg_one", { sql: String(sql), params: params || [] }); },
    execute: function(sql, params) { return __treQueueOp(call, "pg_exec", { sql: String(sql), params: params || [] }); }
  };
  ctx.live = {
    invalidate: function(topic) { return __treQueueOp(call, "live_invalidate", { topic: String(topic) }); },
    publish: function(topic, value) { return __treQueueOp(call, "live_pub", { topic: String(topic), value: value == null ? "" : String(value) }); }
  };
  return ctx;
}

function __treStartCall(kind, key, argsJson, ctx) {
  var id = __treNextCall++;
  var call = { status: "running", pending: [], callbacks: Object.create(null), nextOp: 1 };
  __treCalls[id] = call;
  var handlers = kind === "tool" ? __treTools : kind === "action" ? __treActions : kind === "deferred" ? __treStreams : __treLoaders;
  function fail(err) {
    call.status = "error";
    call.error = {
      message: err && err.message ? String(err.message) : String(err),
      status: err && err.status ? Number(err.status) : 500
    };
  }
  try {
    var fn = handlers[key];
    if (!fn) throw new Error("Missing JS handler: " + key);
    __treBuildCtx(ctx, call);
    var result = kind === "tool" ? fn(ctx, JSON.parse(argsJson)) : fn(ctx);
    Promise.resolve(result).then(function(val) {
      try {
        var body = JSON.stringify(val == null && (kind === "loader" || kind === "action") ? {} : val);
        call.body = body === undefined ? "null" : body;
        call.status = "done";
      } catch (err) {
        fail(err);
      }
    }, fail);
  } catch (err) {
    fail(err);
  }
  return id;
}

function __trePollCall(id) {
  var call = __treCalls[id];
  if (call.status === "done") {
    delete __treCalls[id];
    return "D" + call.body;
  }
  if (call.status === "error") {
    delete __treCalls[id];
    return "E" + JSON.stringify(call.error);
  }
  var ops = call.pending;
  call.pending = [];
  return "P" + JSON.stringify(ops);
}

function __treResolveOp(callId, id, ok, payload) {
  var callbacks = __treCalls[callId].callbacks;
  var cb = callbacks[id];
  delete callbacks[id];
  if (!cb) return;
  if (ok) cb.resolve(payload);
  else {
    var error = new Error(payload.message);
    error.status = payload.status;
    cb.reject(error);
  }
}

function __treDropCall(id) {
  delete __treCalls[id];
}

function __trePlanQuery(sql, params) {
  return { kind: "pg_query", payload: { sql: String(sql), params: params || [] } };
}
function __trePlanQueryOne(sql, params) {
  return { kind: "pg_one", payload: { sql: String(sql), params: params || [] } };
}
function __trePlanError(id, err) {
  delete __treCalls[id];
  return "E" + JSON.stringify({
    message: err && err.message ? String(err.message) : String(err),
    status: err && err.status ? Number(err.status) : 500
  });
}
function __trePlanPoll(id, result) {
  if (result.done) {
    delete __treCalls[id];
    var body = JSON.stringify(result.value == null ? {} : result.value);
    return "D" + (body === undefined ? "null" : body);
  }
  result.value.id = id;
  return "P" + id + ":" + JSON.stringify(result.value);
}
function __trePlanStart(key, ctx) {
  var id = __treNextCall++;
  try {
    ctx.pg = { query: __trePlanQuery, queryOne: __trePlanQueryOne };
    var generator = __trePlans[key](ctx);
    __treCalls[id] = generator;
    return __trePlanPoll(id, generator.next());
  } catch (err) {
    return __trePlanError(id, err);
  }
}
function __trePlanResume(id, ok, payload) {
  try {
    var generator = __treCalls[id];
    if (ok) return __trePlanPoll(id, generator.next(payload));
    var error = new Error(payload.message);
    error.status = payload.status;
    return __trePlanPoll(id, generator.throw(error));
  } catch (err) {
    return __trePlanError(id, err);
  }
}
"#,
    );
    if release.uses_params_runtime() {
        let params = tre_compiler::transpile::transpile_ts_to_esm(
            "@tre/params/index.ts", include_str!("../embedded/packages/params/index.ts"),
        )?;
        boot.push_str("const __treParams = (() => {\n");
        for line in params.lines() {
            boot.push_str(line.strip_prefix("export ").unwrap_or(line));
            boot.push('\n');
        }
        boot.push_str("return Object.freeze({ defineParams, string, int, bool, oneOf, list }); })();\n");
    }
    for (route, code) in &release.js_loaders {
        let key = serde_json::to_string(route).map_err(|e| TreError::from_code(TreCode::Q0202, e.to_string()))?;
        boot.push_str(&format!("__treLoaders[{key}] = {code};\n"));
    }
    for (route, plan) in plans {
        let key = serde_json::to_string(route).map_err(|e| TreError::from_code(TreCode::Q0202, e.to_string()))?;
        boot.push_str(&format!("__trePlans[{key}] = {};\n", plan.javascript));
    }
    for (route, code) in &release.js_actions {
        let key = serde_json::to_string(route).map_err(|e| TreError::from_code(TreCode::Q0202, e.to_string()))?;
        boot.push_str(&format!("__treActions[{key}] = {code};\n"));
    }
    for (route, loaders) in &release.js_stream_loaders {
        for (name, code) in loaders {
            let key = serde_json::to_string(&deferred_key(route, name)).map_err(|e| TreError::from_code(TreCode::Q0202, e.to_string()))?;
            boot.push_str(&format!("__treStreams[{key}] = {code};\n"));
        }
    }
    for tool in release.mcp_tools.values().flatten() {
        if let Some(code) = &tool.handler_js {
            let key = serde_json::to_string(&tool.name).map_err(|e| TreError::from_code(TreCode::Q0202, e.to_string()))?;
            boot.push_str(&format!("__treTools[{key}] = {code};\n"));
        }
    }
    boot.push_str("'ok';\n");
    iso.render_js(&boot)?;
    if !plans.is_empty() {
        eprintln!("[tre serve] compiled {} sequential PostgreSQL loader plan(s), {} with text-row projection",
            plans.len(), plans.values().filter(|plan| plan.projection.is_some()).count());
    }
    Ok(iso)
}

enum DynSqlParam<'a> {
    Text(&'a str),
    Json(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    Null(Option<String>),
}

impl<'a> DynSqlParam<'a> {
    fn from_json(v: &'a serde_json::Value) -> Self {
        match v {
            serde_json::Value::Null => Self::Null(None),
            serde_json::Value::Bool(b) => Self::Bool(*b),
            serde_json::Value::Number(n) => {
                if let Some(i) = n.as_i64() {
                    Self::Int(i)
                } else {
                    Self::Float(n.as_f64().unwrap_or(0.0))
                }
            }
            serde_json::Value::String(s) => Self::Text(s),
            other => Self::Json(other.to_string()),
        }
    }

    fn as_to_sql(&self) -> &dyn tre_router::postgres::types::ToSql {
        match self {
            Self::Text(s) => s,
            Self::Json(s) => s,
            Self::Int(i) => i,
            Self::Float(f) => f,
            Self::Bool(b) => b,
            Self::Null(n) => n,
        }
    }
}

enum JsHandler<'a> {
    Loader,
    PublicRegion,
    Action,
    Deferred,
    Tool(&'a Value),
}

struct HostOpError {
    message: String,
    status: u16,
}

#[derive(serde::Deserialize)]
struct PendingHostOp<'a> {
    id: u64,
    #[serde(borrow)]
    kind: Cow<'a, str>,
    #[serde(borrow)]
    payload: HostOpPayload<'a>,
}

#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct HostOpPayload<'a> {
    #[serde(borrow)]
    sql: Cow<'a, str>,
    params: Value,
    #[serde(borrow)]
    topic: Cow<'a, str>,
    #[serde(borrow)]
    value: Cow<'a, str>,
}

impl HostOpError {
    fn internal(message: impl Into<String>) -> Self {
        Self { message: message.into(), status: 500 }
    }

    fn from_tre(error: TreError) -> Self {
        Self { message: error.what, status: error.status }
    }
}

struct JsCall<'a> {
    isolate: &'a WorkerJsIsolate,
    pending: Option<u64>,
    quickjs: Option<&'a std::cell::Cell<route_profile::Timing>>,
}

impl Drop for JsCall<'_> {
    fn drop(&mut self) {
        if let Some(id) = self.pending {
            let _ = route_profile::measure_sync(self.quickjs, || self.isolate.call::<_, ()>("__treDropCall", (id,)));
        }
    }
}

async fn query_pg_rows(
    db: Option<&tre_router::postgres::Pool>,
    db_deadline: std::time::Instant,
    payload: &HostOpPayload<'_>,
    profile: Option<&route_profile::RouteProfile>,
) -> Result<Vec<tre_router::postgres::Row>, HostOpError> {
    let params_vec: Vec<_> = payload.params.as_array()
        .map(|array| array.iter().map(DynSqlParam::from_json).collect())
        .unwrap_or_default();
    let refs: Vec<&dyn tre_router::postgres::types::ToSql> =
        params_vec.iter().map(DynSqlParam::as_to_sql).collect();
    query_pg(db, db_deadline, payload.sql.as_ref(), &refs, profile).await
}

async fn query_pg(
    db: Option<&tre_router::postgres::Pool>,
    db_deadline: std::time::Instant,
    sql: &str,
    params: &[&dyn tre_router::postgres::types::ToSql],
    profile: Option<&route_profile::RouteProfile>,
) -> Result<Vec<tre_router::postgres::Row>, HostOpError> {
    let pool = db.ok_or_else(|| HostOpError::internal("Database is not configured"))?;
    if let Some(profile) = profile {
        profile.queries.set(profile.queries.get() + 1);
        profile.pool_waiting_before.set(profile.pool_waiting_before.get().max(pool.stats().waiting));
    }
    route_profile::measure(profile.map(|p| &p.postgres),
        postgres_before(db_deadline, pool.query(sql, params))).await
        .map_err(HostOpError::from_tre)
}

async fn execute_pg_read(
    db: Option<&tre_router::postgres::Pool>,
    db_deadline: std::time::Instant,
    payload: &HostOpPayload<'_>,
    first_only: bool,
    profile: Option<&route_profile::RouteProfile>,
) -> Result<Vec<u8>, HostOpError> {
    let rows = query_pg_rows(db, db_deadline, payload, profile).await?;
    route_profile::measure_sync(profile.map(|p| &p.bridge), || {
        pg_bridge::encode_rows(&rows, first_only).map_err(|error| HostOpError::internal(error.to_string()))
    })
}

fn decode_js_route_error(payload: &str) -> Result<TreError, TreError> {
    let error: Value = serde_json::from_str(payload)
        .map_err(|e| TreError::from_code(TreCode::Q0202, format!("invalid JS route error: {e}")))?;
    let msg = error.get("message").and_then(|v| v.as_str()).unwrap_or("JS route handler failed");
    let status = error.get("status").and_then(|v| v.as_u64()).unwrap_or(500) as u16;
    let code = if status == 503 { TreCode::Q0304 } else { TreCode::Q0202 };
    let mut err = TreError::from_code(code, msg.to_string());
    err.status = status;
    Ok(err)
}

fn host_operation_result(result: Result<Vec<u8>, HostOpError>) -> (bool, Vec<u8>) {
    match result {
        Ok(json) => (true, json),
        Err(error) => (false, serde_json::json!({"message": error.message, "status": error.status}).to_string().into_bytes()),
    }
}

async fn run_read_loader_plan(
    iso: &WorkerJsIsolate,
    key: &str,
    ctx_json: Vec<u8>,
    db: Option<&tre_router::postgres::Pool>,
    profile: Option<&route_profile::RouteProfile>,
    projection: Option<&ReadProjection>,
    mut prefetched: Option<native_read::Prefetched<'_>>,
) -> Result<AotRenderContext, TreError> {
    let db_deadline = postgres_deadline();
    let quickjs = profile.map(|p| &p.quickjs);
    let bridge = profile.map(|p| &p.bridge);
    let invalid = || TreError::from_code(TreCode::Q0202, "invalid compiled loader continuation");
    // The generator preserves its lexical state across the database await.
    // A dropped Rust future releases that state without rerunning the query.
    let mut call = JsCall { isolate: iso, pending: None, quickjs };
    let mut projected: Option<(&str, Vec<BTreeMap<String, String>>)> = None;
    let mut poll = route_profile::measure_sync(quickjs, ||
        iso.call_with_json::<_, String>("__trePlanStart", (key,), ctx_json))?;
    for _ in 0..512 {
        match poll.as_bytes().first() {
            Some(b'D') => {
                call.pending = None;
                return route_profile::measure_sync(profile.map(|p| &p.aot_context), || {
                    let mut context = json_to_aot_context(&poll[1..])?;
                    if let Some((field, rows)) = projected {
                        // The continuation can only test the count of the
                        // projected rows. Its other props still come from JS.
                        let key = format!("props.{field}");
                        if context.dynamics.remove(&format!("{key}.length")).is_none() {
                            return Err(invalid());
                        }
                        context.lists.insert(key, rows);
                    }
                    Ok(context)
                });
            }
            Some(b'E') => {
                call.pending = None;
                return Err(route_profile::measure_sync(bridge, || decode_js_route_error(&poll[1..]))?);
            }
            Some(b'P') => {
                let (call_id, data) = poll[1..].split_once(':').ok_or_else(invalid)?;
                let id = call_id.parse::<u64>().map_err(|_| invalid())?;
                if call.pending.is_some_and(|previous| previous != id) {
                    return Err(invalid());
                }
                call.pending = Some(id);
                let op: PendingHostOp<'_> = route_profile::measure_sync(bridge, || serde_json::from_str(data)
                    .map_err(|e| TreError::from_code(TreCode::Q0202, format!("invalid compiled loader operation: {e}"))))?;
                if op.id != id || !matches!(op.kind.as_ref(), "pg_query" | "pg_one") {
                    return Err(invalid());
                }
                if projected.is_some() {
                    return Err(invalid());
                }
                let first_only = op.kind == "pg_one";
                let rows = match prefetched.take() {
                    Some(prior) => prior.resume(first_only, &op.payload).ok_or_else(invalid)?,
                    None => query_pg_rows(db, db_deadline, &op.payload, profile).await,
                };
                let result = match rows {
                    Ok(rows) => {
                        if first_only && !rows.is_empty() && matches!(projection, Some(ReadProjection::One)) {
                            if let Some(display_rows) = route_profile::measure_sync(bridge, || pg_bridge::text_render_rows(&rows)) {
                                // If the row exists, the verified continuation
                                // can only return that row. JsCall releases the
                                // dormant generator without executing it.
                                if let Some(profile) = profile {
                                    profile.native_projection.set(true);
                                }
                                return route_profile::measure_sync(profile.map(|p| &p.aot_context), || {
                                    let row = display_rows.into_iter().next().ok_or_else(invalid)?;
                                    let mut context = AotRenderContext::default();
                                    context.dynamics.extend(row.into_iter().map(|(name, value)| (format!("props.{name}"), value)));
                                    Ok(context)
                                });
                            }
                        }
                        route_profile::measure_sync(bridge, || {
                            if let Some(ReadProjection::List { field }) = projection.filter(|_| !first_only) {
                                if let Some(display_rows) = pg_bridge::text_render_rows(&rows) {
                                    if let Some(profile) = profile {
                                        profile.native_projection.set(true);
                                    }
                                    let placeholder = format!("{{\"length\":{}}}", display_rows.len()).into_bytes();
                                    projected = Some((field.as_str(), display_rows));
                                    return Ok(placeholder);
                                }
                            }
                            pg_bridge::encode_rows(&rows, first_only).map_err(|error| HostOpError::internal(error.to_string()))
                        })
                    }
                    Err(error) => Err(error),
                };
                let (ok, payload) = route_profile::measure_sync(bridge, || host_operation_result(result));
                poll = route_profile::measure_sync(quickjs, ||
                    iso.call_with_json::<_, String>("__trePlanResume", (id, ok), payload))?;
            }
            _ => return Err(invalid()),
        }
    }
    Err(TreError::from_code(TreCode::Q0202, "JS route async turn limit exceeded"))
}

async fn run_js_route_fn(
    iso: &WorkerJsIsolate,
    handler: JsHandler<'_>,
    key: &str,
    ctx_json: Vec<u8>,
    db: Option<&tre_router::postgres::Pool>,
    live: &LiveBroker,
    profile: Option<&route_profile::RouteProfile>,
) -> Result<String, TreError> {
    // Every database operation in this handler spends the same budget, even if
    // user code catches an error or performs several operations in sequence.
    let db_deadline = postgres_deadline();
    let quickjs = profile.map(|p| &p.quickjs);
    let bridge = profile.map(|p| &p.bridge);
    let read_only = matches!(&handler, JsHandler::PublicRegion);
    let (kind, args) = match handler {
        JsHandler::Loader | JsHandler::PublicRegion => ("loader", None),
        JsHandler::Action => ("action", None),
        JsHandler::Deferred => ("deferred", None),
        JsHandler::Tool(args) => ("tool", Some(args.to_string())),
    };
    let id = route_profile::measure_sync(quickjs, || iso.call_with_json::<_, u64>(
        "__treStartCall", (kind, key, args.as_deref().unwrap_or("null")), ctx_json,
    ))?;
    let mut call = JsCall { isolate: iso, pending: Some(id), quickjs };

    for _ in 0..512 {
        let mut poll = route_profile::measure_sync(quickjs, || {
            iso.drain_pending_jobs()?;
            iso.call::<_, String>("__trePollCall", (id,))
        })?;
        // Completed handlers already serialized their return value in QuickJS.
        // Carry it directly across the bridge instead of escaping it as JSON again.
        match poll.as_bytes().first() {
            Some(b'D') => {
                call.pending = None;
                poll.remove(0);
                return Ok(poll);
            }
            Some(b'E') => {
                call.pending = None;
                return Err(route_profile::measure_sync(bridge, || decode_js_route_error(&poll[1..]))?);
            }
            Some(b'P') => {
                let ops: Vec<PendingHostOp<'_>> = route_profile::measure_sync(bridge, || serde_json::from_str(&poll[1..])
                    .map_err(|e| TreError::from_code(TreCode::Q0202, format!("invalid pending host operations: {e}"))))?;
                if ops.is_empty() {
                    return Err(TreError::from_code(
                        TreCode::Q0202,
                        "JS route Promise never settled (unresolved async operation)",
                    ));
                }
                for op in ops {
                    let op_id = op.id;
                    let kind = op.kind.as_ref();
                    let payload = &op.payload;
                    let res: Result<Vec<u8>, HostOpError> = match kind {
                        "pg_query" | "pg_one" =>
                            execute_pg_read(db, db_deadline, payload, kind == "pg_one", profile).await,
                        "pg_exec" | "live_pub" | "live_invalidate" if read_only => {
                            Err(HostOpError::internal("public live region loaders are read-only"))
                        }
                        "pg_exec" => match db {
                            None => Err(HostOpError::internal("Database is not configured")),
                            Some(pool) => {
                                let sql = payload.sql.as_ref();
                                let params_vec: Vec<_> = payload.params
                                    .as_array()
                                    .map(|a| a.iter().map(DynSqlParam::from_json).collect())
                                    .unwrap_or_default();
                                let refs: Vec<&dyn tre_router::postgres::types::ToSql> =
                                    params_vec.iter().map(DynSqlParam::as_to_sql).collect();
                                match postgres_before(db_deadline, pool.execute(sql, &refs)).await {
                                    Ok(n) => Ok(format!("{{\"rowsAffected\":{n}}}").into_bytes()),
                                    Err(e) => Err(HostOpError::from_tre(e)),
                                }
                            }
                        },
                        "live_invalidate" => {
                            live.invalidate_region(payload.topic.as_ref());
                            Ok(b"true".to_vec())
                        }
                        "live_pub" => {
                            let _ = live.publish(payload.topic.as_ref(), SnapshotValue::String(payload.value.to_string())).await;
                            Ok(b"true".to_vec())
                        }
                        other => Err(HostOpError::internal(format!("unknown host op `{other}`"))),
                    };
                    let (ok, val_json) = route_profile::measure_sync(bridge, || host_operation_result(res));
                    route_profile::measure_sync(quickjs, || iso.call_with_json::<_, ()>(
                        "__treResolveOp", (id, op_id, ok), val_json,
                    ))?;
                }
            }
            _ => {
                return Err(TreError::from_code(
                    TreCode::Q0202,
                    "unexpected JS route runner state",
                ));
            }
        }
    }
    Err(TreError::from_code(TreCode::Q0202, "JS route async turn limit exceeded"))
}

fn percent_decode_form_component(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hi = (bytes[i + 1] as char).to_digit(16);
                let lo = (bytes[i + 2] as char).to_digit(16);
                if let (Some(h), Some(l)) = (hi, lo) {
                    out.push(((h << 4) | l) as u8);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn build_js_req_ctx<S>(req: &Req<S>, route: &str, fields: Option<&tre_router::FormFields>) -> Result<String, TreError> {
    #[derive(serde::Serialize)]
    struct UserContext {
        id: String,
    }
    #[derive(serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct RequestContext<'a> {
        #[serde(skip_serializing_if = "Option::is_none")]
        fields: Option<&'a tre_router::FormFields>,
        params: BTreeMap<&'a str, &'a str>,
        path: &'a str,
        query: BTreeMap<&'a str, &'a str>,
        route: &'a str,
        search_params: &'a [(String, String)],
        #[serde(skip_serializing_if = "Option::is_none")]
        user: Option<UserContext>,
    }

    let mut params = BTreeMap::new();
    for seg in route.split('/') {
        let name = seg
            .strip_prefix("{*")
            .or_else(|| seg.strip_prefix('{'))
            .and_then(|s| s.strip_suffix('}'));
        if let Some(key) = name {
            if let Ok(val) = req.param_raw(key) {
                params.insert(key, val);
            }
        }
    }
    let mut search_params = Vec::new();
    if let Some(qs) = req.query_string() {
        for pair in qs.split('&').filter(|s| !s.is_empty()) {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            let key = percent_decode_form_component(k);
            if key != FULL_RENDER_QUERY {
                search_params.push((key, percent_decode_form_component(v)));
            }
        }
    }
    let user = req.extension::<session::Session>().and_then(|session| session.user)
        .map(|id| UserContext { id: id.to_string() });
    let query = search_params.iter().map(|(key, value)| (key.as_str(), value.as_str())).collect();
    serde_json::to_string(&RequestContext {
        fields, params, path: req.path(), query, route, search_params: &search_params, user,
    })
        .map_err(|e| TreError::from_code(TreCode::Q0202, e.to_string()))
}

fn json_to_aot_context(raw: &str) -> Result<AotRenderContext, TreError> {
    loader_props::decode(raw)
        .map_err(|e| TreError::from_code(TreCode::Q0202, format!("invalid JSON from JS loader: {e}")))
}

fn scalar_string(val: Value) -> Option<String> {
    match val {
        serde_json::Value::String(s) => Some(s),
        serde_json::Value::Number(n) => Some(n.to_string()),
        serde_json::Value::Bool(b) => Some(b.to_string()),
        serde_json::Value::Null => Some(String::new()),
        _ => None,
    }
}

fn populate_props_map(
    prefix: &str,
    obj: serde_json::Map<String, Value>,
    ctx: &mut AotRenderContext,
    depth: usize,
) {
    if depth > 4 {
        return;
    }
    for (k, v) in obj {
        let key = format!("{prefix}.{k}");
        match v {
            Value::Object(nested) => populate_props_map(&key, nested, ctx, depth + 1),
            Value::Array(items) => {
                let mut rows = Vec::with_capacity(items.len());
                for item in items {
                    let mut row = BTreeMap::new();
                    if let Value::Object(fields) = item {
                        for (column, value) in fields {
                            if let Some(s) = scalar_string(value) {
                                row.insert(column, s);
                            }
                        }
                    } else if let Some(s) = scalar_string(item) {
                        row.insert(String::new(), s);
                    }
                    rows.push(row);
                }
                ctx.lists.insert(key, rows);
            }
            scalar => {
                if let Some(s) = scalar_string(scalar) {
                    ctx.dynamics.insert(key, s);
                }
            }
        }
    }
}

impl ReleaseApp for JsReleaseApp {
    fn session_database(&self) -> Option<&tre_router::postgres::Pool> {
        self.db.as_ref()
    }
    async fn ready(&self) -> bool {
        match &self.db {
            Some(pool) => postgres_ready(pool).await,
            None => true,
        }
    }

    async fn load_public_region(&self, route: &str, live: &LiveBroker) -> Result<AotRenderContext, TreError> {
        if !self.has_loaders.contains(route) {
            return Ok(AotRenderContext::default());
        }
        let ctx = json!({ "route": route, "path": route, "params": {}, "query": {}, "searchParams": [] });
        let output = run_js_route_fn(self.isolate.as_ref().expect("public region isolate"),
            JsHandler::PublicRegion, route, ctx.to_string().into_bytes(), self.db.as_ref(), live, None).await?;
        json_to_aot_context(&output)
    }

    async fn load_deferred(
        &self, key: &str, context: &str, live: &LiveBroker,
    ) -> Result<AotRenderContext, TreError> {
        let json = run_js_route_fn(
            self.isolate.as_ref().expect("deferred loader isolate"),
            JsHandler::Deferred, key, context.as_bytes().to_vec(), self.db.as_ref(), live, None,
        ).await?;
        let value: Value = serde_json::from_str(&json)
            .map_err(|error| TreError::from_code(TreCode::Q0202, format!("invalid deferred loader JSON: {error}")))?;
        let Value::Object(fields) = value else {
            return Err(TreError::from_code(TreCode::Q0202, "deferred loader must return an object"));
        };
        let mut context = AotRenderContext::default();
        populate_props_map("props", fields, &mut context, 0);
        Ok(context)
    }

    async fn call_mcp_tool(
        &self, name: &str, route: &str, args: Value, live: &LiveBroker,
    ) -> Result<Value, TreError> {
        let ctx = json!({ "route": route, "path": route, "params": {}, "query": {}, "searchParams": [] });
        let result = run_js_route_fn(
            self.isolate.as_ref().expect("release tool isolate"),
            JsHandler::Tool(&args),
            name,
            ctx.to_string().into_bytes(),
            self.db.as_ref(),
            live, None,
        ).await?;
        serde_json::from_str(&result)
            .map_err(|e| TreError::from_code(TreCode::Q0202, format!("invalid MCP tool result: {e}")))
    }

    fn load(
        &self, req: &Req<ReleaseState<Self>>, route: &str,
    ) -> impl std::future::Future<Output = Result<AotRenderContext, TreError>> {
        let has_loader = self.has_loaders.contains(route);
        let route_owned = route.to_owned();
        async move {
            if !has_loader {
                return Ok(AotRenderContext::default());
            }
            // Cap the expensive outstanding GET loader futures in DB-backed
            // releases before either JS or SQL starts. Form submissions and
            // readiness probes keep their existing independent semantics.
            let _slot = if self.db.is_some() && req.method() == "GET" {
                Some(self.loader_slots.acquire()?)
            } else { None };
            let profile = req.extension::<Rc<route_profile::RouteProfile>>().map(Rc::as_ref);
            let mut prefetched = None;
            if let Some(plan) = self.native_reads.get(&route_owned) {
                match native_read::load(plan, req, self.db.as_ref(), profile).await {
                    native_read::Outcome::Context(context) => return Ok(context),
                    native_read::Outcome::Resume(prior) => prefetched = Some(prior),
                    native_read::Outcome::UseJs => {}
                }
            }
            let ctx_json = route_profile::measure_sync(profile.map(|p| &p.bridge), || build_js_req_ctx(req, &route_owned, None))?;
            let isolate = self.isolate.as_ref().expect("loader isolate");
            if self.planned_loaders {
                return run_read_loader_plan(isolate, &route_owned, ctx_json.into_bytes(), self.db.as_ref(),
                    profile, self.read_projections.get(&route_owned), prefetched).await;
            }
            let json_out = run_js_route_fn(isolate, JsHandler::Loader, &route_owned, ctx_json.into_bytes(),
                self.db.as_ref(), &req.state().live, profile).await?;
            route_profile::measure_sync(profile.map(|p| &p.aot_context), || json_to_aot_context(&json_out))
        }
    }

    fn submit(
        &self, req: &Req<ReleaseState<Self>>, route: &str, fields: tre_router::FormFields,
    ) -> impl std::future::Future<Output = Result<Response, TreError>> {
        let has_action = self.has_actions.contains(route);
        let has_loader = self.has_loaders.contains(route);
        let wants_html = !req.header_str("accept").is_some_and(|a| a.contains("application/json"));
        let route_owned = route.to_owned();
        async move {
            if !has_action {
                return Err(TreError::from_code(TreCode::Q0301, format!("no action for `{route_owned}`")));
            }
            let mut fields = fields;
            let form = form_state::take_id(&mut fields);
            let ctx_json = build_js_req_ctx(req, &route_owned, Some(&fields))?;
            let json_out = match run_js_route_fn(
                self.isolate.as_ref().expect("action isolate"),
                JsHandler::Action,
                &route_owned,
                ctx_json.into_bytes(),
                self.db.as_ref(),
                &req.state().live, None,
            )
            .await {
                Ok(out) => out,
                Err(err) if err.status == 422 && wants_html && (has_loader || form.is_some()) => {
                    let mut ctx = self.load(req, &route_owned).await?;
                    if let Some(id) = form.as_deref() {
                        form_state::apply(&mut ctx, id, &fields, Some(&err.what), None);
                    }
                    ctx.dynamics.insert("props.error".to_owned(), err.what);
                    ctx.deferred_html = collect_deferred_panels(deferred_tasks(req, &route_owned)?).await;
                    return req.state().release.render_for_request(req, &route_owned, &ctx, 422);
                }
                Err(err) => return Err(err),
            };
            let parsed: serde_json::Value = serde_json::from_str(&json_out)
                .map_err(|e| TreError::from_code(TreCode::Q0202, format!("invalid action JSON: {e}")))?;
            if let Some(redirect) = parsed.get("redirect").and_then(|v| v.as_str()) {
                let status = parsed.get("status").and_then(|v| v.as_u64()).unwrap_or(303) as u16;
                let response = Response::new(status).try_header("location", redirect)
                    .map_err(|_| TreError::from_code(TreCode::Q0303, "invalid redirect target"))?
                    .header("cache-control", "no-store");
                let message = parsed.get("__treFlash").and_then(Value::as_str);
                return Ok(match message {
                    Some(message) if status == 303 => flash::write(&req, response, redirect, message)?,
                    _ => response,
                });
            }
            if let Some(json_payload) = parsed.get("__treJson") {
                let status = parsed.get("status").and_then(|v| v.as_u64()).unwrap_or(200) as u16;
                let body = serde_json::to_string(json_payload)
                    .map_err(|e| TreError::from_code(TreCode::Q0202, e.to_string()))?;
                return Ok(Response::new(status)
                    .header("content-type", "application/json; charset=utf-8")
                    .header("cache-control", "no-store")
                    .body(body));
            }
            let status = parsed.get("status").and_then(|v| v.as_u64()).unwrap_or(200) as u16;
            let mut ctx = if status >= 400 && has_loader && wants_html {
                self.load(req, &route_owned).await?
            } else {
                AotRenderContext::default()
            };
            if status == 422 && wants_html {
                if let Some(id) = form.as_deref() {
                    let error = parsed.get("error").and_then(Value::as_str);
                    let errors = parsed.get("errors").and_then(Value::as_object);
                    form_state::apply(&mut ctx, id, &fields, error, errors);
                }
            }
            if let Value::Object(obj) = parsed {
                populate_props_map("props", obj, &mut ctx, 0);
            }
            ctx.deferred_html = collect_deferred_panels(deferred_tasks(req, &route_owned)?).await;
            req.state().release.render_for_request(req, &route_owned, &ctx, status)
        }
    }
}

fn versioned_asset(path: &str) -> bool {
    let Some((digest, filename)) = path.strip_prefix("/_tre/releases/").and_then(|rest| rest.split_once('/')) else {
        return false;
    };
    digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        && filename.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && filename.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
        && (filename.ends_with(".js") || filename.ends_with(".wasm") || filename.ends_with(".css"))
}

async fn release_asset<A: ReleaseApp>(req: Req<ReleaseState<A>>) -> Result<Response, GiongWebError> {
    const IMMUTABLE: &str = "public, max-age=31536000, immutable";
    let path = req.path();
    let accepts_gzip = header_accepts_gzip(&req);
    let inm = req.header_str("if-none-match");
    let cache = if versioned_asset(path) {
        if let Some(etag) = req.state().release.asset_etags.get(path) {
            if inm.is_some_and(|h| etag_matches(h, etag)) {
                return Ok(Response::new(304)
                    .header("etag", etag)
                    .header("cache-control", IMMUTABLE)
                    .header("vary", "accept-encoding"));
            }
        }
        if accepts_gzip {
            if let Some(gz) = req.state().release.asset_gzips.get(path) {
                let mut resp = asset_response(path, IMMUTABLE, gz.clone())
                    .header("content-encoding", "gzip")
                    .header("vary", "accept-encoding");
                if let Some(etag) = req.state().release.asset_etags.get(path) {
                    resp = resp.header("etag", etag);
                }
                return Ok(resp);
            }
        }
        if let Some(bytes) = req.state().release.bundle.assets.get(path).filter(|bytes| bytes.len() < 32 * 1024) {
            let mut resp = asset_response(path, IMMUTABLE, bytes.clone())
                .header("vary", "accept-encoding");
            if let Some(etag) = req.state().release.asset_etags.get(path) {
                resp = resp.header("etag", etag);
            }
            return Ok(resp);
        }
        // The same immutable files can be served by old and new workers during rollout.
        let filename = req.state().asset_root.join(path.trim_start_matches('/'));
        match giong::fs::File::open(&filename).await {
            Ok(file) => {
                let len = file.metadata().await.map_err(asset_io_error)?.len();
                return Ok(asset_response(path, IMMUTABLE,
                    giong_http::Body::file_range(file, 0, len)));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(asset_io_error(error)),
        }
        IMMUTABLE
    } else {
        "no-cache"
    };
    Ok(generation_asset(&req.state().release, path, cache, accepts_gzip, inm))
}

fn asset_io_error(error: std::io::Error) -> GiongWebError {
    GiongWebError::new(500, "tre_asset_io", "Unable to read the release asset")
        .with_source(error)
}

fn generation_asset(
    generation: &ProjectGeneration,
    path: &str,
    cache_control: &str,
    accepts_gzip: bool,
    if_none_match: Option<&str>,
) -> Response {
    let Some(asset) = generation.bundle.assets.get(path) else {
        return tre_error_response(&TreError::from_code(TreCode::Q0301, format!("missing asset `{path}`")));
    };
    let etag = generation.asset_etags.get(path);
    if let (Some(e), Some(inm)) = (etag, if_none_match) {
        if etag_matches(inm, e) {
            return Response::new(304)
                .header("etag", e)
                .header("cache-control", cache_control)
                .header("vary", "accept-encoding");
        }
    }
    let mut resp = if accepts_gzip {
        if let Some(gz) = generation.asset_gzips.get(path) {
            asset_response(path, cache_control, gz.clone())
                .header("content-encoding", "gzip")
                .header("vary", "accept-encoding")
        } else {
            asset_response(path, cache_control, asset.clone())
                .header("vary", "accept-encoding")
        }
    } else {
        asset_response(path, cache_control, asset.clone())
    };
    if let Some(e) = etag {
        resp = resp.header("etag", e);
    }
    resp
}

fn asset_response(path: &str, cache_control: &str, body: impl Into<giong_http::Body>) -> Response {
    let content_type = if path.ends_with(".wasm") {
        "application/wasm"
    } else if path.ends_with(".css") {
        "text/css; charset=utf-8"
    } else {
        "application/javascript; charset=utf-8"
    };
    Response::new(200)
        .header("content-type", content_type)
        .header("cache-control", cache_control)
        .header("x-content-type-options", "nosniff")
        .body(body)
}

type DevRouteApp = Rc<App<ReleaseState<JsReleaseApp>>>;

struct DevState {
    generation: Arc<Mutex<Arc<ProjectGeneration>>>,
    source_root: Arc<PathBuf>,
    live: LiveBroker,
    telemetry: TreTelemetryHub,
    build_status: Option<Arc<Mutex<dev_indicator::BuildStatus>>>,
    trace: Option<dev_indicator::TraceCapture>,
    route_app: RefCell<Option<(Arc<ProjectGeneration>, DevRouteApp)>>,
    media_mounts: Arc<Vec<tre_router::media::MediaMountConfig>>,
}

/// Runs a live development server (`tre dev`) with Oxc recompilation, AOT SSR execution,
/// SSE HMR events (`/_tre/dev-events`), and `tre-mcp` observability.
pub fn run_dev_server(src_root: &Path, http_addr: &str, mcp_addr: Option<&str>) -> std::io::Result<()> {
    run_dev_server_with_inspect(src_root, http_addr, mcp_addr, false)
}

pub fn run_dev_server_with_inspect(
    src_root: &Path, http_addr: &str, mcp_addr: Option<&str>, inspect: bool,
) -> std::io::Result<()> {
    let requested = inspect || std::env::var("TRE_DEV_INDICATOR").as_deref() == Ok("1");
    let indicator = requested && dev_indicator::loopback(http_addr);
    if requested && !indicator {
        eprintln!("[tre dev] Tre Dev tools are available on a loopback address (for example 127.0.0.1:8080)");
    }
    let started = std::time::Instant::now();
    let initial_plan = compile_route_plan(src_root, indicator).map_err(|errs| {
        let msg = errs.into_iter().map(|e| e.explain()).collect::<Vec<_>>().join("\n");
        std::io::Error::new(std::io::ErrorKind::InvalidInput, msg)
    })?;
    let initial = ProjectGeneration::prepare(&initial_plan, false, StyleDelivery::External, indicator)
        .map_err(|errs| std::io::Error::other(errs.into_iter().map(|e| e.explain()).collect::<Vec<_>>().join("\n")))?;
    typegen::sync_route_types_from_modules(src_root, &initial_plan.routes);
    let (region_limit, pg_bridge) = live_regions::configuration()?;
    let (region_hub, region_rx) = RegionHub::new(region_limit, &initial.bundle.manifest.live_regions);
    let region_rx = Mutex::new(Some(region_rx));
    let build_status = indicator
        .then(|| Arc::new(Mutex::new(dev_indicator::BuildStatus::initial(started.elapsed()))));
    let telemetry = TreTelemetryHub::new();
    telemetry.set_manifest(initial.bundle.manifest.clone());
    let generation = Arc::new(Mutex::new(Arc::new(initial)));
    let live_hub = LiveHub::new();

    let rt = giong::Builder::new()
        .workers(1)
        .shutdown_on_signals(true)
        .build()?;
    let dev_runtime = rt.handle();

    let mut dev_mcp_rx = None;
    let _mcp = if let Some(addr) = mcp_addr {
        let initial_mcp = &generation.lock().unwrap().mcp_tools;
        let mut config = TreMcpConfig::tcp(addr, telemetry.clone(), live_hub.clone())
            .runtime(rt.handle());
        if let Some(token) = std::env::var("TRE_MCP_TOKEN").ok().filter(|t| !t.is_empty()) {
            config = config.token(token);
            if indicator || !initial_mcp.is_empty() {
                let (bound, mut rxs) = bind_mcp_route_tools(config, initial_mcp, 1, indicator)
                    .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e.explain()))?;
                config = bound;
                dev_mcp_rx = rxs.pop();
            }
        } else {
            if indicator || !initial_mcp.is_empty() {
                eprintln!("[tre dev] set TRE_MCP_TOKEN (>=16 chars) to expose Tre-specific tools on MCP");
            }
            config = config.allow_unauthenticated();
        }
        Some(
            config
                .start()
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.explain()))?,
        )
    } else {
        None
    };
    let dev_mcp_rx = Mutex::new(dev_mcp_rx);

    // Poll route sources and CSS, then publish the rebuilt generation.
    let watch_root = src_root.to_path_buf();
    let watch_generation = generation.clone();
    let watch_tel = telemetry.clone();
    let watch_hub = live_hub.clone();
    let watch_regions = region_hub.clone();
    let watch_build_status = build_status.clone();
    let watch_diagnostics_root = indicator.then(|| route_source_directory(src_root).canonicalize()).transpose()?;
    let trace_root = watch_diagnostics_root.clone();
    std::thread::spawn(move || {
        let mut prev = snapshot_mtimes(&watch_root).unwrap_or_default();
        loop {
            std::thread::sleep(Duration::from_millis(300));
            let Ok(next) = snapshot_mtimes(&watch_root) else {
                continue;
            };
            if next != prev {
                prev = next;
                let started = std::time::Instant::now();
                match compile_route_plan(&watch_root, indicator).and_then(|plan| {
                    let next = ProjectGeneration::prepare(&plan, false, StyleDelivery::External, indicator)?;
                    typegen::sync_route_types_from_modules(&watch_root, &plan.routes);
                    Ok(next)
                }) {
                    Ok(next) => {
                        watch_tel.set_manifest(next.bundle.manifest.clone());
                        let mut current = watch_generation.lock().unwrap();
                        watch_regions.configure(&next.bundle.manifest.live_regions);
                        *current = Arc::new(next);
                        if let Some(status) = &watch_build_status {
                            status.lock().unwrap().finish(started.elapsed(), Vec::new(), 0);
                        }
                        watch_hub.broadcast("tre-hmr", SnapshotValue::String("reload".into()));
                        eprintln!("[tre dev] rebuilt cleanly");
                    }
                    Err(errs) => {
                        if let (Some(status), Some(root)) = (&watch_build_status, &watch_diagnostics_root) {
                            let duration = started.elapsed();
                            let diagnostics = dev_indicator::diagnostics(root, &errs);
                            status.lock().unwrap().finish(duration, diagnostics, errs.len());
                        }
                        for e in errs {
                            eprintln!("[tre dev] {}", e.explain());
                        }
                    }
                }
            }
        }
    });

    let addr = http_addr.to_string();
    let source_root = Arc::new(src_root.to_path_buf());
    let dev_media_mounts = pin::find_pin(src_root)
        .map(|p| p.media_mounts)
        .unwrap_or_default();
    if !dev_media_mounts.is_empty() {
        let initial_gen = generation.lock().unwrap();
        let route_patterns: Vec<&str> = initial_gen
            .bundle
            .manifest
            .routes
            .keys()
            .map(String::as_str)
            .collect();
        tre_router::media::validate_mounts(&dev_media_mounts, &route_patterns)
            .map_err(|msg| std::io::Error::new(std::io::ErrorKind::InvalidInput, msg))?;
    }
    let dev_media_mounts = Arc::new(dev_media_mounts);
    rt.run(move |_worker| {
        let rx = live_hub.register_worker(32);
        let broker = LiveBroker::new(live_hub.clone()).with_regions(region_hub.clone());
        if let Some(rx) = region_rx.lock().unwrap().take() {
            let generation = generation.clone();
            let mut cached: Option<(Arc<ProjectGeneration>, Rc<JsReleaseApp>)> = None;
            live_regions::render_pump(move || {
                let release = generation.lock().unwrap().clone();
                if let Some((previous, app)) = &cached {
                    if Arc::ptr_eq(previous, &release) {
                        return Ok((release, app.clone()));
                    }
                }
                let app = Rc::new(JsReleaseApp::try_new(&release)?);
                cached = Some((release.clone(), app.clone()));
                Ok((release, app))
            }, broker.clone(), region_hub.clone(), rx);
            live_regions::listen(region_hub.clone(), pg_bridge.clone());
        }
        broker.register_topic("tre-hmr", SnapshotValue::String("ready".into()));
        broker.spawn_hub_pump(rx);
        let trace = trace_root.clone().map(|root| dev_indicator::TraceCapture::new(dev_runtime.clone(), root));
        if let Some(mcp_rx) = dev_mcp_rx.lock().unwrap().take() {
            drop(giong::spawn(giong::until_shutdown(serve_dev_mcp(
                mcp_rx,
                generation.clone(),
                broker.clone(),
                trace.clone(),
                build_status.clone(),
            ))));
        }

        let mut router = Router::new();
        if indicator {
            router = router
                .get("/_tre/dev-indicator.js", dev_indicator::js::<DevState>)
                .get("/_tre/dev-indicator.css", dev_indicator::css::<DevState>)
                .get("/_tre/dev-status", dev_status)
                .get("/_tre/dev-source", dev_source)
                .post("/_tre/dev-trace", dev_trace_start);
        }
        for mount in dev_media_mounts.iter() {
            let pattern = mount.wildcard_route();
            router = router
                .get(&pattern, dev_media_mount)
                .route("HEAD", &pattern, dev_media_mount);
        }
        let app = router
            .post("/_tre/dev-telemetry", dev_telemetry)
            .get("/_tre/dev-events", dev_hmr_sse)
            .get("/_tre/live-region", dev_live_region)
            .get("/_tre/{*path}", dev_asset)
            .get("/", dev_aot_page)
            .get("/{*path}", dev_aot_page)
            .post("/", dev_aot_page)
            .post("/{*path}", dev_aot_page)
            .route("OPTIONS", "/", dev_aot_page)
            .route("OPTIONS", "/{*path}", dev_aot_page)
            .build(DevState {
                generation: generation.clone(),
                source_root: source_root.clone(),
                live: broker,
                telemetry: telemetry.clone(),
                build_status: build_status.clone(),
                trace,
                route_app: RefCell::new(None),
                media_mounts: dev_media_mounts.clone(),
            });

        let bind_addr = addr.clone();
        async move {
            let listener = TcpListener::bind(&bind_addr).expect("bind tre dev");
            eprintln!("[tre dev] listening on http://{bind_addr}");
            Server::new().serve(listener, app).await;
        }
    })
}

async fn dev_status(req: Req<DevState>) -> Result<Response, GiongWebError> {
    if !dev_indicator::local_request(&req) {
        return Ok(Response::new(404));
    }
    let state = req.state();
    let build = state.build_status.as_ref().expect("indicator route enabled").lock().unwrap().clone();
    let generation = state.generation.lock().unwrap().clone();
    let trace = state.trace.as_ref().expect("indicator route enabled").report(&generation);
    let runtime = giong::observe::worker_stats();
    giong_web::json(200, &json!({
        "build": build,
        "trace": trace,
        "driver": giong::driver_kind().to_string(),
        "tasks": runtime.tasks,
        "inflight": runtime.inflight,
        "live_regions": state.live.regions().map(RegionHub::metrics),
    })).map(|response| response.header("cache-control", "no-store"))
}

async fn dev_source(req: Req<DevState>) -> Result<Response, GiongWebError> {
    if !dev_indicator::local_request(&req) {
        return Ok(Response::new(404));
    }
    let (Some(path), Some(line), Some(column)) = (
        req.query_param::<String>("path")?,
        req.query_param::<u32>("line")?,
        req.query_param::<u32>("column")?,
    ) else {
        return Ok(Response::new(404));
    };
    let state = req.state();
    let generation = state.generation.lock().unwrap().clone();
    let Some(map) = generation.bundle.dev_source_maps.get(&path) else {
        return Ok(Response::new(404));
    };
    let Ok(root) = route_source_directory(&state.source_root).canonicalize() else {
        return Ok(Response::new(404));
    };
    let Some(source) = dev_indicator::mapped_source(&root, map, line, column) else {
        return Ok(Response::new(404));
    };
    giong_web::json(200, &source).map(|response| response.header("cache-control", "no-store"))
}

async fn dev_trace_start(req: Req<DevState>) -> Result<Response, GiongWebError> {
    if !dev_indicator::local_request(&req) {
        return Ok(Response::new(404));
    }
    if req.header("origin").is_none() || tre_router::verify_same_origin(&req).is_err() {
        return Ok(Response::new(403));
    }
    let state = req.state();
    let generation = state.generation.lock().unwrap().clone();
    let trace = state.trace.as_ref().expect("indicator route enabled");
    Ok(Response::new(if trace.start(generation) { 202 } else { 409 }).header("cache-control", "no-store"))
}

async fn dev_hmr_sse(req: Req<DevState>) -> Result<Response, GiongWebError> {
    match req.state().live.subscribe_sse_from(&["tre-hmr".to_string()], req.header_str("last-event-id")) {
        Ok(r) => Ok(r),
        Err(e) => Ok(tre_error_response(&e)),
    }
}

async fn dev_live_region(req: Req<DevState>) -> Result<Response, GiongWebError> {
    live_region_response(&req, &req.state().live)
}

async fn dev_aot_page(req: Req<DevState>) -> Result<Response, GiongWebError> {
    let state = req.state();
    let generation = state.generation.lock().unwrap().clone();
    let app = {
        let mut cached = state.route_app.borrow_mut();
        if cached
            .as_ref()
            .is_none_or(|(previous, _)| !Arc::ptr_eq(previous, &generation))
        {
            let app = match JsReleaseApp::try_new(&generation) {
                Ok(app) => app,
                Err(e) => return Ok(tre_error_response(&e)),
            };
            let routes = project_routes(Router::new(), &generation).build(ReleaseState {
                release: generation.clone(),
                asset_root: state.source_root.clone(),
                live: state.live.clone(),
                app: Rc::new(app),
                profile_routes: false,
                media_mounts: state.media_mounts.clone(),
                security_headers: Arc::new(None),
            });
            *cached = Some((generation, Rc::new(routes)));
        }
        cached.as_ref().expect("dev routes").1.clone()
    };
    Ok(app.handle(req.into_http()).await)
}

async fn dev_media_mount(req: Req<DevState>) -> Result<Response, GiongWebError> {
    Ok(serve_request_media_mount(&req, &req.state().media_mounts))
}

async fn dev_asset(req: Req<DevState>) -> Result<Response, GiongWebError> {
    let generation = req.state().generation.lock().unwrap().clone();
    let accepts_gzip = header_accepts_gzip(&req);
    let inm = req.header_str("if-none-match");
    Ok(generation_asset(&generation, req.path(), "no-cache", accepts_gzip, inm))
}

async fn dev_telemetry(req: Req<DevState>) -> Result<Response, GiongWebError> {
    let snapshot: BrowserTelemetrySnapshot = req.json()?;
    req.state().telemetry.record_browser_inspect(snapshot);
    Ok(Response::new(204))
}
