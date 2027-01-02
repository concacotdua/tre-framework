//! Hybrid Client Island & Opt-in SPA Zone primitives (`client:load`, `client:visible`, `client:idle`, `client:spa`).
//! Balances compute across Gióng (server) and the browser (client CPU/RAM/WASM)
//! to minimize physical server infrastructure load without forcing a monolithic JS runtime.

use serde::{Deserialize, Serialize};

/// When a `<tre-island>` client chunk should be fetched and mounted on the browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClientHydrationMode {
    /// Fetch and mount immediately on page load (high-priority interactive controls).
    Load,
    /// Defer fetch & execution until scrolled into the viewport (`IntersectionObserver`).
    Visible,
    /// Defer fetch & execution until the browser main thread is idle (`requestIdleCallback`).
    Idle,
    /// Mount a full client-side SPA zone (offloads 100% of UI state/filtering/canvas to client CPU).
    Spa,
}

impl ClientHydrationMode {
    pub fn as_attr(self) -> &'static str {
        match self {
            Self::Load => "load",
            Self::Visible => "visible",
            Self::Idle => "idle",
            Self::Spa => "spa",
        }
    }

    pub fn from_directive(directive: &str) -> Option<Self> {
        match directive.trim() {
            "client:load" | "load" => Some(Self::Load),
            "client:visible" | "visible" => Some(Self::Visible),
            "client:idle" | "idle" => Some(Self::Idle),
            "client:spa" | "spa" => Some(Self::Spa),
            _ => None,
        }
    }
}

/// Metadata for a hybrid client island embedded inside a server-rendered Tre route.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientIslandMeta {
    pub id: String,
    pub module: String,
    pub mode: ClientHydrationMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub props_json: Option<String>,
}

fn escape_attr_minimal(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Renders the declarative `<tre-island>` HTML host element with SSR fallback content.
/// The client loader fetches `module` only when `mode` triggers, offloading compute to the browser.
pub fn render_island_host(meta: &ClientIslandMeta, ssr_fallback_html: &str) -> String {
    let id = escape_attr_minimal(&meta.id);
    let module = escape_attr_minimal(&meta.module);
    let mode = meta.mode.as_attr();
    match &meta.props_json {
        Some(props) if !props.is_empty() => {
            let escaped_props = escape_attr_minimal(props);
            format!(
                "<tre-island data-tre-island=\"{id}\" data-tre-mode=\"{mode}\" data-tre-module=\"{module}\" data-tre-props=\"{escaped_props}\">{ssr_fallback_html}</tre-island>"
            )
        }
        _ => format!(
            "<tre-island data-tre-island=\"{id}\" data-tre-mode=\"{mode}\" data-tre-module=\"{module}\">{ssr_fallback_html}</tre-island>"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_client_directives_and_renders_island_host() {
        assert_eq!(ClientHydrationMode::from_directive("client:load"), Some(ClientHydrationMode::Load));
        assert_eq!(ClientHydrationMode::from_directive("client:visible"), Some(ClientHydrationMode::Visible));
        assert_eq!(ClientHydrationMode::from_directive("client:idle"), Some(ClientHydrationMode::Idle));
        assert_eq!(ClientHydrationMode::from_directive("client:spa"), Some(ClientHydrationMode::Spa));
        assert_eq!(ClientHydrationMode::from_directive("unknown"), None);

        let meta = ClientIslandMeta {
            id: "big-table".to_owned(),
            module: "/_tre/islands/big-table.js".to_owned(),
            mode: ClientHydrationMode::Visible,
            props_json: Some("{\"rows\":10000}".to_owned()),
        };
        let html = render_island_host(&meta, "<p>Loading table...</p>");
        assert!(html.contains("data-tre-island=\"big-table\""));
        assert!(html.contains("data-tre-mode=\"visible\""));
        assert!(html.contains("data-tre-module=\"/_tre/islands/big-table.js\""));
        assert!(html.contains("data-tre-props=\"{&quot;rows&quot;:10000}\""));
        assert!(html.contains("<p>Loading table...</p></tre-island>"));
    }
}
