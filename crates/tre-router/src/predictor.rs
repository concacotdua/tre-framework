use std::collections::BTreeMap;
use tre_core::TreManifest;

/// Per-worker lock-free Markov transition table for predictive QRL preloading.
#[derive(Debug, Default)]
pub struct EarlyHintPredictor {
    base_hints: BTreeMap<String, Vec<(String, f64)>>,
    transitions: BTreeMap<String, BTreeMap<String, u64>>,
}

impl EarlyHintPredictor {
    pub fn from_manifest(manifest: &TreManifest) -> Self {
        let mut base_hints: BTreeMap<String, Vec<(String, f64)>> = BTreeMap::new();
        for edge in &manifest.early_hints {
            base_hints
                .entry(edge.route.clone())
                .or_default()
                .push((edge.chunk_path.clone(), edge.weight));
        }
        for list in base_hints.values_mut() {
            list.sort_by(|a, b| b.1.total_cmp(&a.1));
        }
        Self {
            base_hints,
            transitions: BTreeMap::new(),
        }
    }

    /// Records a user navigation `from_route -> to_route` on this worker.
    pub fn observe_transition(&mut self, from_route: &str, to_route: &str) {
        if from_route == to_route {
            return;
        }
        let counts = self
            .transitions
            .entry(from_route.to_string())
            .or_default();
        *counts.entry(to_route.to_string()).or_insert(0) += 1;
    }

    /// Returns critical QRL chunks for `route` plus top likely next-navigation chunks.
    pub fn predict_chunks(&self, route: &str, limit: usize) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(list) = self.base_hints.get(route) {
            for (path, _) in list {
                if out.len() >= limit {
                    return out;
                }
                if !out.contains(path) {
                    out.push(path.clone());
                }
            }
        }

        // Also include top chunk of the most probable next route if budget remains.
        if out.len() < limit {
            if let Some(next_map) = self.transitions.get(route) {
                if let Some((best_next, _)) = next_map.iter().max_by_key(|(_, c)| *c) {
                    if let Some(next_chunks) = self.base_hints.get(best_next) {
                        for (path, _) in next_chunks {
                            if out.len() >= limit {
                                break;
                            }
                            if !out.contains(path) {
                                out.push(path.clone());
                            }
                        }
                    }
                }
            }
        }
        out
    }
}
