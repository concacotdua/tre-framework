//! Compile-time delivery plan for small self-contained route stylesheets.
//!
//! Keep the original external asset byte-for-byte (immutable cache and rollback),
//! and only inline text whose interpretation is independent of stylesheet URLs
//! and the HTML raw-text parser. Unsupported syntax remains external; no CSS
//! rewriting/minification occurs here.

use std::collections::BTreeSet;
use tre_core::{manifest::InlineStyleMeta, TreCode, TreError};
use crate::BundleArtifact;

/// Total uncompressed inline CSS budget per document.
pub const INLINE_CSS_BUDGET: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StyleDelivery {
    #[default]
    InlineSmall,
    External,
}

/// Rejects style assets that look like accidental TypeScript/TSX source files
/// before publishing them as CSS.
pub fn reject_tsx_in_css(path: &str, bytes: &[u8]) -> Result<(), TreError> {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Ok(());
    };
    for raw_line in text.lines().take(40) {
        let line = raw_line.trim_start();
        if line.starts_with("export default ")
            || line.starts_with("export function ")
            || line.starts_with("export async function ")
            || (line.starts_with("import ") && line.contains(" from "))
        {
            return Err(TreError::from_code(
                TreCode::Q0401,
                format!("{path}: stylesheet contains TypeScript/TSX syntax (`{line}`)"),
            ));
        }
    }
    Ok(())
}

/// Conservative classification, not a general CSS parser. Unknown syntax
/// (including URL-bearing or escaped tokens) stays external. CR/NUL and '<'
/// would alter the exact bytes or HTML raw-text parsing; quoted strings and CSS
/// escapes can encode resource references, so those stay external as well.
pub fn inline_css_text(bytes: &[u8]) -> Option<&str> {
    let css = std::str::from_utf8(bytes).ok()?;
    if css.is_empty() || css.len() > INLINE_CSS_BUDGET
        || bytes.iter().any(|b| matches!(*b, b'<' | b'\\' | b'"' | b'\'' | b'\r' | 0))
        || css.starts_with('\u{feff}')
    { return None; }
    let lower = css.to_ascii_lowercase();
    if lower.contains("url") { return None; }
    let bytes = lower.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        if *byte != b'@' { continue; }
        let name = bytes[index + 1..].split(|b| !b.is_ascii_alphabetic() && *b != b'-').next()?;
        if !matches!(name, b"media" | b"supports" | b"container" | b"layer" | b"keyframes" | b"-webkit-keyframes") {
            return None;
        }
    }
    Some(css)
}

/// CSP hash source for the exact style text. SHA-256 produces 32 bytes, hence
/// one standard base64 padding character (the existing Tre encoder is URL-safe).
pub fn css_csp_hash(bytes: &[u8]) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, bytes);
    let base64 = tre_core::snapshot::base64url_encode(digest.as_ref()).replace('-', "+").replace('_', "/");
    format!("sha256-{base64}=")
}

pub fn plan_inline_styles(bundle: &mut BundleArtifact, delivery: StyleDelivery) {
    for route in bundle.manifest.routes.values_mut() {
        route.inline_styles.clear();
        if delivery == StyleDelivery::External { continue; }
        let mut remaining = INLINE_CSS_BUDGET;
        for path in &route.stylesheets {
            let Some(bytes) = bundle.assets.get(path) else { continue; };
            if bytes.len() > remaining || inline_css_text(bytes).is_none() { continue; }
            route.inline_styles.push(InlineStyleMeta { path: path.clone(), csp_sha256: css_csp_hash(bytes) });
            remaining -= bytes.len();
        }
    }
}

/// Validate the serialized plan at startup. Never trust metadata alone when
/// emitting raw text into a compiled document. The hot render path sees only
/// preconstructed head strings.
pub fn validate_inline_styles(bundle: &BundleArtifact) -> Result<(), TreError> {
    for (pattern, route) in &bundle.manifest.routes {
        let invalid = || TreError::from_code(TreCode::Q0104, format!("invalid inline stylesheet plan for {pattern}"));
        let mut selected = BTreeSet::new();
        let mut remaining = INLINE_CSS_BUDGET;
        for item in &route.inline_styles {
            if !route.stylesheets.contains(&item.path) || !selected.insert(&item.path) { return Err(invalid()); }
            let bytes = bundle.assets.get(&item.path).ok_or_else(invalid)?;
            if bytes.len() > remaining || inline_css_text(bytes).is_none() || css_csp_hash(bytes) != item.csp_sha256 {
                return Err(invalid());
            }
            remaining -= bytes.len();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conservative_classification_preserves_safe_css_and_falls_back() {
        let good = b":root{color:red} @media (scripting: none) { .helper {display:none} }";
        assert_eq!(inline_css_text(good).unwrap().as_bytes(), good);
        for bad in [
            b"@import 'x.css';".as_slice(), b".x{background:URL(a.png)}", b".x{background:u\\72l(a.png)}",
            b".x{background:image-set('x.png' 1x)}", b".x{content:'text'}", b"/* </style */",
            b".x{color:red}\r\n", b"@namespace svg url(x);", b"@charset \"UTF-8\";", b".x\0{}",
        ] { assert!(inline_css_text(bad).is_none()); }
        assert!(inline_css_text(&vec![b'x'; INLINE_CSS_BUDGET+1]).is_none());
    }

    #[test]
    fn csp_hash_is_standard_padded_base64() {
        assert_eq!(css_csp_hash(b""), "sha256-47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=");
    }
}
