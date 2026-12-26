use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Metadata for a compiled QRL client chunk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChunkMeta {
    pub id: String,
    pub path: String,
    pub symbol: String,
    pub module: String,
    pub raw_bytes: usize,
    pub gzip_bytes: usize,
    #[serde(default)]
    pub captures: Vec<String>,
    #[serde(default)]
    pub deps: Vec<String>,
    #[serde(default)]
    pub is_wasm: bool,
    #[serde(default)]
    pub is_interactive: bool,
}

/// Compiler-proven small, self-contained stylesheet. The asset remains available
/// at its immutable URL, and the hash covers the exact inline text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InlineStyleMeta {
    pub path: String,
    pub csp_sha256: String,
}

/// Opt-in session behavior for browser routes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionPolicy {
    Login,
    Required,
    Logout,
}

/// Metadata for a compiled Tre route.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteMeta {
    pub pattern: String,
    #[serde(default)]
    pub methods: Vec<String>,
    #[serde(default)]
    pub qrl_ids: Vec<String>,
    #[serde(default)]
    pub has_loader: bool,
    #[serde(default)]
    pub has_action: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionPolicy>,
    #[serde(default)]
    pub live_topics: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stylesheets: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inline_styles: Vec<InlineStyleMeta>,
}

/// Markov prefetch transition probability from a route to a chunk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EarlyHintEdge {
    pub route: String,
    pub chunk_path: String,
    pub weight: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveRegionMeta {
    pub id: String,
    pub topic: String,
    pub route: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_refresh: Option<u16>,
}

/// Build-time manifest emitted by `tre-compiler` / `tre-bundler` and read by `tre-router` + `tre-mcp`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TreManifest {
    pub version: u32,
    #[serde(default)]
    pub routes: BTreeMap<String, RouteMeta>,
    #[serde(default)]
    pub chunks: BTreeMap<String, ChunkMeta>,
    #[serde(default)]
    pub early_hints: Vec<EarlyHintEdge>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub live_regions: Vec<LiveRegionMeta>,
}

impl Default for TreManifest {
    fn default() -> Self {
        Self {
            version: 1,
            routes: BTreeMap::new(),
            chunks: BTreeMap::new(),
            early_hints: Vec::new(),
            live_regions: Vec::new(),
        }
    }
}

impl TreManifest {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns up to `limit` highest-weighted preload chunk paths for `route`.
    pub fn critical_hints_for(&self, route: &str, limit: usize) -> Vec<&str> {
        let mut matches: Vec<&EarlyHintEdge> = self
            .early_hints
            .iter()
            .filter(|e| e.route == route)
            .collect();
        matches.sort_by(|a, b| b.weight.total_cmp(&a.weight));
        matches
            .into_iter()
            .take(limit)
            .map(|e| e.chunk_path.as_str())
            .collect()
    }
}
