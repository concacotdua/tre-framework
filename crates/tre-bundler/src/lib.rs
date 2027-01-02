//! # tre-bundler
//!
//! Takes [`tre_compiler::CompileOutput`] modules, clusters small QRL chunks when
//! configured, measures raw & compressed sizes, and produces a [`TreManifest`]
//! plus immutable `/_tre/*.js` chunk assets for `tre-router`.

pub mod style_delivery;

use std::collections::BTreeMap;

use miniz_oxide::deflate::compress_to_vec;
use serde::{Deserialize, Serialize};
use tre_compiler::{BoundaryKind, CompileOutput, CompiledQrl};
use tre_core::{ChunkMeta, EarlyHintEdge, RouteMeta, TreManifest};

pub const PAGE_QRL_REGISTRY_ID: &str = "tre-qrl-registry";

/// Bundling strategy options.
#[derive(Debug, Clone, Copy)]
pub struct BundleOptions {
    /// Whether to merge tiny non-wasm event chunks from the same module into a shared bundle.
    pub cluster_small_chunks: bool,
    /// Size threshold (bytes) under which same-module QRLs can be co-clustered.
    pub cluster_threshold_bytes: usize,
}

impl Default for BundleOptions {
    fn default() -> Self {
        Self {
            cluster_small_chunks: true,
            cluster_threshold_bytes: 1024,
        }
    }
}

/// A route module paired with its compiled AST output.
#[derive(Debug, Clone)]
pub struct CompiledRouteModule {
    pub route_pattern: String,
    pub output: CompileOutput,
}

/// Final build artifact ready for `tre-router` and `tre-mcp`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BundleArtifact {
    pub manifest: TreManifest,
    /// Map of URL path (e.g. `"/_tre/c_xxx.js"`) -> UTF-8 JS chunk bytes.
    pub assets: BTreeMap<String, Vec<u8>>,
    /// In-memory only. Maps may contain source that must never be a public asset.
    #[serde(skip)]
    pub dev_source_maps: BTreeMap<String, String>,
}

/// Bundles compiled route modules into immutable QRL chunks and a [`TreManifest`].
pub fn bundle_routes(modules: &[CompiledRouteModule], opts: BundleOptions) -> BundleArtifact {
    let mut manifest = TreManifest::new();
    let mut assets = BTreeMap::new();
    let mut dev_source_maps = BTreeMap::new();

    for rm in modules {
        let mut route_qrl_ids = Vec::new();
        let mut route_chunk_paths = Vec::new();

        // Separate clusterable tiny event chunks vs standalone chunks (components/wasm/large).
        let (small_events, standalone): (Vec<&CompiledQrl>, Vec<&CompiledQrl>) =
            rm.output.qrl_chunks.iter().partition(|q| {
                opts.cluster_small_chunks
                    && q.source_map.is_none()
                    && !q.is_wasm
                    && q.kind == BoundaryKind::ClientQrl
                    && q.code.len() <= opts.cluster_threshold_bytes
            });

        for q in standalone {
            let path = if let Some(map) = &q.source_map {
                let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
                digest.update(q.code.as_bytes());
                digest.update(map.as_bytes());
                let suffix: String = digest.finish().as_ref()[..12].iter()
                    .map(|byte| format!("{byte:02x}")).collect();
                let path = format!("/_tre/{}-{suffix}.js", q.id);
                dev_source_maps.insert(path.clone(), map.clone());
                path
            } else {
                format!("/_tre/{}.js", q.id)
            };
            let bytes = q.code.as_bytes().to_vec();
            let gzip_bytes = compressed_estimate(&bytes);

            manifest.chunks.insert(
                q.id.as_str().to_string(),
                ChunkMeta {
                    id: q.id.as_str().to_string(),
                    path: path.clone(),
                    symbol: format!("{}_{}", q.id, q.symbol),
                    module: rm.output.module_path.clone(),
                    raw_bytes: bytes.len(),
                    gzip_bytes,
                    captures: q.captures.clone(),
                    deps: Vec::new(),
                    is_wasm: q.is_wasm,
                    is_interactive: q.kind != BoundaryKind::Component,
                },
            );
            assets.insert(path.clone(), bytes);
            route_qrl_ids.push(q.id.as_str().to_string());
            route_chunk_paths.push((path, if q.kind == BoundaryKind::Component { 0.85 } else { 0.70 }));
        }

        if small_events.len() > 1 {
            // Cluster tiny same-module event QRLs into one HTTP/2 cacheable chunk to avoid waterfall.
            let cluster_id = format!(
                "cluster_{:08x}",
                fnv1a32(rm.output.module_path.as_bytes())
            );
            let cluster_path = format!("/_tre/{cluster_id}.js");
            let mut combined = String::from("// Clustered by tre-bundler\nimport { useLexicalScope } from './kernel.js';\n");
            for q in &small_events {
                // Strip duplicate import line when clustering.
                for line in q.code.lines() {
                    if !line.starts_with("// Generated") && !line.starts_with("import { useLexicalScope }") {
                        combined.push_str(line);
                        combined.push('\n');
                    }
                }
            }
            let bytes = combined.into_bytes();
            let gzip_bytes = compressed_estimate(&bytes);
            assets.insert(cluster_path.clone(), bytes.clone());

            for q in small_events {
                manifest.chunks.insert(
                    q.id.as_str().to_string(),
                    ChunkMeta {
                        id: q.id.as_str().to_string(),
                        path: cluster_path.clone(),
                        symbol: format!("{}_{}", q.id, q.symbol),
                        module: rm.output.module_path.clone(),
                        raw_bytes: bytes.len(),
                        gzip_bytes,
                        captures: q.captures.clone(),
                        deps: Vec::new(),
                        is_wasm: false,
                        is_interactive: true,
                    },
                );
                route_qrl_ids.push(q.id.as_str().to_string());
            }
            route_chunk_paths.push((cluster_path, 0.90));
        } else {
            for q in small_events {
                let path = format!("/_tre/{}.js", q.id);
                let bytes = q.code.as_bytes().to_vec();
                let gzip_bytes = compressed_estimate(&bytes);
                manifest.chunks.insert(
                    q.id.as_str().to_string(),
                    ChunkMeta {
                        id: q.id.as_str().to_string(),
                        path: path.clone(),
                        symbol: format!("{}_{}", q.id, q.symbol),
                        module: rm.output.module_path.clone(),
                        raw_bytes: bytes.len(),
                        gzip_bytes,
                        captures: q.captures.clone(),
                        deps: Vec::new(),
                        is_wasm: false,
                        is_interactive: true,
                    },
                );
                assets.insert(path.clone(), bytes);
                route_qrl_ids.push(q.id.as_str().to_string());
                route_chunk_paths.push((path, 0.75));
            }
        }

        let mut methods = vec!["GET".to_string()];
        if rm.output.has_action {
            methods.push("POST".to_string());
        }

        let mut stylesheets = Vec::new();
        for stylesheet in &rm.output.stylesheets {
            let digest = ring::digest::digest(&ring::digest::SHA256, stylesheet.as_bytes());
            let hash = digest.as_ref().iter().map(|byte| format!("{byte:02x}")).collect::<String>();
            let path = format!("/_tre/style-{hash}.css");
            assets.entry(path.clone()).or_insert_with(|| stylesheet.as_bytes().to_vec());
            if !stylesheets.contains(&path) {
                stylesheets.push(path);
            }
        }

        manifest.routes.insert(
            rm.route_pattern.clone(),
            RouteMeta {
                pattern: rm.route_pattern.clone(),
                methods,
                qrl_ids: route_qrl_ids,
                has_loader: rm.output.has_loader,
                has_action: rm.output.has_action,
                session: rm.output.session,
                live_topics: rm.output.live_topics.clone(),
                stylesheets,
                inline_styles: Vec::new(),
            },
        );

        for (chunk_path, weight) in route_chunk_paths {
            manifest.early_hints.push(EarlyHintEdge {
                route: rm.route_pattern.clone(),
                chunk_path,
                weight,
            });
        }
    }

    // Include Oxc-transpiled @tre/core browser kernel as `/_tre/kernel.js`.
    if let Ok(kernel_bytes) = build_browser_kernel(Some(&manifest), false, !dev_source_maps.is_empty()) {
        assets.insert("/_tre/kernel.js".to_string(), kernel_bytes);
    }
    if modules.iter().any(|rm| !rm.output.live_topics.is_empty() || aot_uses_enhance(&rm.output.aot_components)) {
        assets.insert("/_tre/enhance.js".to_string(), build_enhance_asset());
    }
    if modules.iter().any(|route| aot_uses_headless(&route.output.aot_components)) {
        let source = include_str!("../embedded/packages/headless/enhance.ts");
        let script = tre_compiler::transpile_minified_ts_to_esm("headless.ts", source).unwrap_or_default();
        assets.insert("/_tre/headless.js".into(), script.into_bytes());
    }
    if modules.iter().any(|route| aot_uses_islands(&route.output.aot_components)) {
        let source = concat!(
            include_str!("../embedded/packages/core/src/islands.ts"),
            "\n",
            include_str!("islands_boot.ts"),
        );
        let script = tre_compiler::transpile_minified_ts_to_esm("islands.ts", source).unwrap_or_default();
        assets.insert("/_tre/islands.js".into(), script.into_bytes());
    }
    if modules.iter().any(|route| route.output.aot_components.iter().any(|component| {
        component.ops.iter().any(|op| matches!(op, tre_core::TemplateOp::LiveRegion { .. }))
    })) {
        let source = include_str!("../embedded/packages/live/regions.ts");
        let script = tre_compiler::transpile_minified_ts_to_esm("regions.ts", source).unwrap_or_default();
        assets.insert("/_tre/regions.js".into(), script.into_bytes());
    }
    if modules.iter().any(|route| !route.output.js_stream_loaders.is_empty()) {
        assets.insert("/_tre/stream.js".to_string(), include_bytes!("../embedded/packages/core/src/stream.js").to_vec());
    }

    BundleArtifact { manifest, assets, dev_source_maps }
}

/// Gives every asset a generation URL derived from the input assets' bytes.
pub fn version_release_assets(bundle: &mut BundleArtifact) -> Result<String, tre_core::TreError> {
    version_assets(bundle, false)
}

/// Publishes a kernel that reads its QRL registry from the current release page.
pub fn version_release_assets_for_routes(bundle: &mut BundleArtifact) -> Result<String, tre_core::TreError> {
    version_assets(bundle, true)
}

fn version_assets(bundle: &mut BundleArtifact, route_registry: bool) -> Result<String, tre_core::TreError> {
    const KERNEL: &str = "/_tre/kernel.js";
    let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
    // Bump this domain if the relocation rules ever change.
    digest.update(b"tre-release-assets-v2");
    digest.update(&[u8::from(route_registry)]);
    for (path, bytes) in &bundle.assets {
        digest.update(&(path.len() as u64).to_be_bytes());
        digest.update(path.as_bytes());
        digest.update(&(bytes.len() as u64).to_be_bytes());
        digest.update(bytes);
    }
    // A different compiled style delivery plan is a different generation,
    // even when all external asset bytes are identical.
    if bundle.manifest.routes.values().any(|route| !route.inline_styles.is_empty()) {
        digest.update(b"tre-inline-css-v1");
        for (pattern, route) in &bundle.manifest.routes {
            digest.update(&(pattern.len() as u64).to_be_bytes());
            digest.update(pattern.as_bytes());
            digest.update(&(route.inline_styles.len() as u64).to_be_bytes());
            for style in &route.inline_styles {
                digest.update(&(style.path.len() as u64).to_be_bytes());
                digest.update(style.path.as_bytes());
                digest.update(style.csp_sha256.as_bytes());
            }
        }
    }
    let hash = digest.finish();
    let generation = hash.as_ref().iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    let prefix = format!("/_tre/releases/{generation}");
    let relocate = |path: &str| format!("{prefix}/{}", path.trim_start_matches("/_tre/"));
    let kernel_path = relocate(KERNEL);
    for chunk in bundle.manifest.chunks.values_mut() {
        chunk.path = relocate(&chunk.path);
    }
    for hint in &mut bundle.manifest.early_hints {
        hint.chunk_path = relocate(&hint.chunk_path);
    }
    for route in bundle.manifest.routes.values_mut() {
        for stylesheet in &mut route.stylesheets {
            *stylesheet = relocate(stylesheet);
        }
        for style in &mut route.inline_styles {
            style.path = relocate(&style.path);
        }
    }
    let mut assets = BTreeMap::new();
    for (path, bytes) in std::mem::take(&mut bundle.assets) {
        if path == KERNEL {
            continue;
        }
        assets.insert(relocate(&path), bytes);
    }
    let registry = if route_registry { None } else { Some(&bundle.manifest) };
    assets.insert(kernel_path.clone(), build_browser_kernel(registry, true, false)?);
    bundle.assets = assets;
    Ok(kernel_path)
}

/// Minifies CSS by stripping comments and collapsing redundant whitespace.
pub fn minify_css(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    let mut prev_space = false;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i += 2;
            continue;
        }
        let c = bytes[i] as char;
        if c.is_ascii_whitespace() {
            if !prev_space && !out.ends_with(['{', '}', ':', ';', ',']) {
                out.push(' ');
                prev_space = true;
            }
        } else {
            if matches!(c, '{' | '}' | ':' | ';' | ',') && out.ends_with(' ') {
                out.pop();
            }
            out.push(c);
            prev_space = false;
        }
        i += 1;
    }
    out.trim().to_string()
}

/// Compiles `@tre/core` (`snapshot.ts` + `kernel.ts`) into a single runnable browser ESM `/_tre/kernel.js`
/// using Oxc's TypeScript transpiler.
pub fn build_browser_kernel_asset() -> Result<Vec<u8>, tre_core::TreError> {
    build_browser_kernel(Some(&TreManifest::new()), false, false)
}

fn build_browser_kernel(manifest: Option<&TreManifest>, minify: bool, dev_errors: bool) -> Result<Vec<u8>, tre_core::TreError> {
    const SCHEMA_TS: &str = include_str!("../embedded/packages/core/src/snapshot-schema.ts");
    const DECODER_TS: &str = include_str!("../embedded/packages/core/src/snapshot-decode.ts");
    const ENCODER_TS: &str = include_str!("../embedded/packages/core/src/snapshot-encode.ts");
    const KERNEL_TS: &str = include_str!("../embedded/packages/core/src/kernel.ts");

    let filtered_kernel: String = KERNEL_TS
        .lines()
        .filter(|line| !line.contains("./snapshot.ts"))
        .collect::<Vec<_>>()
        .join("\n");

    let decoder = DECODER_TS.lines().filter(|line| !line.starts_with("import ")).collect::<Vec<_>>().join("\n");
    // The versioned route-registry release kernel only reads server snapshots.
    // Keep the full public TypeScript API and legacy kernel encoder intact.
    let encoder = if manifest.is_some() {
        ENCODER_TS.lines().filter(|line| !line.starts_with("import ")).collect::<Vec<_>>().join("\n")
    } else { String::new() };
    let registry = if let Some(manifest) = manifest {
        let modules: BTreeMap<_, _> = manifest.chunks.iter()
            .filter(|(_, chunk)| chunk.is_interactive)
            .map(|(id, chunk)| (id, (&chunk.path, &chunk.symbol)))
            .collect();
        let modules_json = serde_json::to_string(&modules)
            .map_err(|error| tre_core::TreError::from_code(tre_core::TreCode::Q0104, error.to_string()))?;
        format!("const treModules = {modules_json};\nfunction readTreModules() {{ return treModules; }}")
    } else {
        format!(r#"let treRegistrySource;
let treModules;
function readTreModules() {{
  const source = document.getElementById("{PAGE_QRL_REGISTRY_ID}")?.textContent || "{{}}";
  if (source !== treRegistrySource) {{
    treModules = JSON.parse(source);
    treRegistrySource = source;
  }}
  return treModules;
}}"#)
    };
    let handler_error = if dev_errors {
        r#", undefined, (error: unknown) => {
    console.error(error);
    document.dispatchEvent(new CustomEvent("tre:handler-error", { detail: error }));
  }"#
    } else {
        ""
    };
    let combined_ts = format!(
        r#"{SCHEMA_TS}
{decoder}
{encoder}
{filtered_kernel}
{registry}
let treKernel;
export function autoBootTre() {{
  if (typeof document === "undefined") return;
  return treKernel ??= bootResumableKernel(document, async (id) => {{
    const modules = readTreModules();
    const entry = Object.hasOwn(modules, id) ? modules[id] : undefined;
    if (!entry) throw new Error("TRE-Q0001: unknown QRL " + id);
    const [path, symbol] = entry;
    const chunk = await import(path);
    const handler = chunk[symbol];
    if (typeof handler !== "function") throw new Error("TRE-Q0001: missing export " + symbol);
    return handler;
  }}{handler_error});
}}
autoBootTre();
"#
    );
    let transpile = if minify {
        tre_compiler::transpile_minified_ts_to_esm
    } else {
        tre_compiler::transpile_ts_to_esm
    };
    let js = transpile("kernel.ts", &combined_ts)?;
    Ok(js.into_bytes())
}

/// Compresses `input` into an RFC 1952 gzip byte stream (for pre-compressed assets & HTTP responses).
pub fn gzip_bytes(input: &[u8]) -> Vec<u8> {
    let deflated = compress_to_vec(input, 6);
    let mut out = Vec::with_capacity(10 + deflated.len() + 8);
    // RFC 1952 header: ID1, ID2, CM=deflate, FLG=0, MTIME=0, XFL=0, OS=Unix(3)
    out.extend_from_slice(&[0x1f, 0x8b, 0x08, 0x00, 0, 0, 0, 0, 0x00, 0x03]);
    out.extend_from_slice(&deflated);
    out.extend_from_slice(&crc32_ieee(input).to_le_bytes());
    out.extend_from_slice(&(input.len() as u32).to_le_bytes());
    out
}

fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc: u32 = 0xffff_ffff;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

pub fn aot_uses_enhance(components: &[tre_core::AotComponent]) -> bool {
    components_use_attr(components, &["tre:nav", "tre:enhance"])
}

pub fn aot_uses_headless(components: &[tre_core::AotComponent]) -> bool {
    components_use_attr(components, &["data-tre-headless"])
}

pub fn aot_uses_islands(components: &[tre_core::AotComponent]) -> bool {
    components_use_attr(components, &["data-tre-module"])
}

pub fn aot_uses_flash(components: &[tre_core::AotComponent]) -> bool {
    components_use_attr(components, &["data-tre-flash"])
}

fn components_use_attr(components: &[tre_core::AotComponent], names: &[&str]) -> bool {
    fn uses(ops: &[tre_core::TemplateOp], names: &[&str]) -> bool {
        ops.iter().any(|op| match op {
            tre_core::TemplateOp::OpenTag { attrs, .. } => {
                attrs.iter().any(|(key, _)| names.contains(&key.as_str()))
            }
            tre_core::TemplateOp::Conditional { truthy, falsy, .. } => {
                uses(truthy, names) || uses(falsy, names)
            }
            tre_core::TemplateOp::Each { body, .. } | tre_core::TemplateOp::LiveRegion { children: body, .. } => uses(body, names),
            tre_core::TemplateOp::Suspense { fallback, children, .. } => {
                uses(fallback, names) || uses(children, names)
            }
            _ => false,
        })
    }
    components.iter().any(|component| uses(&component.ops, names))
}

/// Compiles the browser enhancement module. Serve it beside the bundle's `kernel.js`.
pub fn build_enhance_asset() -> Vec<u8> {
    const ENHANCE_TS: &str = include_str!("../embedded/packages/core/src/enhance.ts");
    const LIVE_TS: &str = include_str!("../embedded/packages/live/src/index.ts");
    let source = [LIVE_TS, ENHANCE_TS].into_iter().flat_map(str::lines)
        .filter(|line| !line.starts_with("import ")).collect::<Vec<_>>().join("\n");
    let source = format!("import {{ createSignal, decodeSnapshot, type Signal, type SnapshotEntry }} from './kernel.js';\n{source}");
    tre_compiler::transpile_minified_ts_to_esm("enhance.ts", &source)
        .unwrap_or_default()
        .into_bytes()
}

fn compressed_estimate(bytes: &[u8]) -> usize {
    gzip_bytes(bytes).len()
}

fn fnv1a32(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0x811c9dc5;
    for &b in bytes {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x01000193);
    }
    h
}
