//! In-memory route, media-mount, and AOT SSR test harness (`tre test`).
//! Verifies route compilation, media mount conflict rules, and zero-port
//! AOT SSR rendering in milliseconds without binding any TCP socket.

use std::path::Path;
use std::time::Instant;

use tre_core::ContainerId;
use tre_ssr::{render_aot_component, AotRenderContext, HtmlWriter};

#[derive(Debug, Clone)]
pub struct TestSummary {
    pub routes_checked: usize,
    pub ssr_rendered: usize,
    pub media_mounts_checked: usize,
    pub elapsed_ms: u128,
}

/// Runs in-memory verification over `routes_dir` (and optional `tre.toml` media mounts).
pub fn run_in_memory_tests(routes_dir: &Path) -> Result<TestSummary, String> {
    let started = Instant::now();
    let modules = crate::check_project(routes_dir).map_err(|errs| {
        errs.iter()
            .map(|e| e.explain())
            .collect::<Vec<_>>()
            .join("\n")
    })?;
    if modules.is_empty() {
        return Err(format!("no routes found in {}", routes_dir.display()));
    }

    // 1. Validate declarative media mounts if tre.toml is present
    let mut media_mounts_checked = 0;
    if let Some(pin) = crate::pin::find_pin(routes_dir) {
        if !pin.media_mounts.is_empty() {
            let patterns: Vec<&str> = modules.iter().map(|m| m.route_pattern.as_str()).collect();
            tre_router::media::validate_mounts(&pin.media_mounts, &patterns)?;
            media_mounts_checked = pin.media_mounts.len();
        }
    }

    // 2. Smoke-render every static (non-loader) AOT page in memory
    let mut ssr_rendered = 0;
    let ctx = AotRenderContext::default();
    for m in &modules {
        let Some(page) = m.output.aot_components.first() else {
            return Err(format!(
                "route `{}` ({}) has no server-rendered page component",
                m.route_pattern, m.output.module_path
            ));
        };
        if !m.output.has_loader {
            let mut writer = HtmlWriter::new();
            let cid = ContainerId::new("tre-test");
            render_aot_component(page, &cid, &ctx, &mut writer)
                .map_err(|e| format!("route `{}` failed SSR: {}", m.route_pattern, e.explain()))?;
            let html = writer.into_string();
            if html.is_empty() {
                return Err(format!(
                    "route `{}` rendered empty HTML in memory",
                    m.route_pattern
                ));
            }
            ssr_rendered += 1;
        }
    }

    Ok(TestSummary {
        routes_checked: modules.len(),
        ssr_rendered,
        media_mounts_checked,
        elapsed_ms: started.elapsed().as_millis(),
    })
}
