use std::collections::BTreeMap;
use giong_web::Req;
use tre_core::{TreCode, TreError};

/// Reads an ASCII/UTF-8 HTTP header from `giong_web::Req` safely.
pub fn header_str<'a, S>(req: &'a Req<S>, name: &str) -> Option<&'a str> {
    req.header(name).and_then(|b| std::str::from_utf8(b).ok())
}

/// Verifies `Origin` (or `Referer` fallback when `Origin` is absent) matches `Host` to block CSRF.
pub fn verify_same_origin<S>(req: &Req<S>) -> Result<(), TreError> {
    let candidate = if let Some(origin) = req.header("origin") {
        let origin = std::str::from_utf8(origin).map_err(|_| {
            TreError::from_code(TreCode::Q0303, "Origin must be a valid HTTP origin")
        })?;
        Some((origin, true))
    } else if let Some(referer) = req.header("referer") {
        let referer = std::str::from_utf8(referer).map_err(|_| {
            TreError::from_code(TreCode::Q0303, "Referer must be a valid HTTP URL")
        })?;
        Some((referer, false))
    } else {
        None
    };

    let Some((raw_url, strict_origin)) = candidate else {
        return Ok(());
    };
    let Some(host) = header_str(req, "host") else {
        return Err(TreError::from_code(
            TreCode::Q0303,
            "missing `Host` header on cross-check with `Origin`/`Referer`",
        ));
    };

    let rest = raw_url
        .strip_prefix("https://")
        .or_else(|| raw_url.strip_prefix("http://"))
        .unwrap_or("");
    let authority = if strict_origin {
        if rest.bytes().any(|b| matches!(b, b'/' | b'?' | b'#' | b'@')) {
            return Err(TreError::from_code(TreCode::Q0303, "Origin must be an HTTP authority"));
        }
        rest
    } else {
        let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
        if auth.contains('@') {
            return Err(TreError::from_code(TreCode::Q0303, "Referer must not contain userinfo"));
        }
        auth
    };

    if !authority.eq_ignore_ascii_case(host) {
        return Err(TreError::from_code(
            TreCode::Q0303,
            format!("Origin `{authority}` does not match Host `{host}`"),
        ));
    }
    Ok(())
}

/// Returns `true` if the client prefers HTML (Zero-JS progressive `<form>` submit).
pub fn wants_html<S>(req: &Req<S>) -> bool {
    if req.header("x-tre-rpc").is_some() {
        return false;
    }
    header_str(req, "accept").is_some_and(|a| a.contains("text/html"))
}

/// Uniformly parses `application/x-www-form-urlencoded` or `application/json` action payloads.
pub fn parse_action_fields<S>(req: &Req<S>) -> Result<BTreeMap<String, String>, TreError> {
    let ct = header_str(req, "content-type").unwrap_or("");
    let body = req.body();

    if ct.contains("application/json") {
        let val: serde_json::Value = serde_json::from_slice(body).map_err(|e| {
            TreError::from_code(TreCode::Q0302, format!("invalid JSON action body: {e}"))
        })?;
        let obj = val.as_object().ok_or_else(|| {
            TreError::from_code(TreCode::Q0302, "JSON action body must be an object")
        })?;
        let mut out = BTreeMap::new();
        for (k, v) in obj {
            let s = match v {
                serde_json::Value::String(s) => s.clone(),
                serde_json::Value::Null => String::new(),
                other => other.to_string(),
            };
            out.insert(k.clone(), s);
        }
        return Ok(out);
    }

    // Default: application/x-www-form-urlencoded
    let raw = std::str::from_utf8(body).map_err(|_| {
        TreError::from_code(TreCode::Q0302, "form body is not valid UTF-8")
    })?;
    let mut out = BTreeMap::new();
    for pair in raw.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let key = percent_decode_form(k)?;
        let value = percent_decode_form(v)?;
        if out.insert(key, value).is_some() {
            return Err(TreError::from_code(TreCode::Q0302, "duplicate form field"));
        }
    }
    Ok(out)
}

fn percent_decode_form(input: &str) -> Result<String, TreError> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' => {
                if i + 2 >= bytes.len() {
                    return Err(TreError::from_code(
                        TreCode::Q0302,
                        "truncated percent-encoding in form payload",
                    ));
                }
                let hi = hex_val(bytes[i + 1])?;
                let lo = hex_val(bytes[i + 2])?;
                out.push((hi << 4) | lo);
                i += 3;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| {
        TreError::from_code(TreCode::Q0302, "decoded form field is not valid UTF-8")
    })
}

fn hex_val(b: u8) -> Result<u8, TreError> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(TreError::from_code(
            TreCode::Q0302,
            "invalid hex digit in form payload",
        )),
    }
}
