use std::fmt::Write;

use giong_web::{Req, Response};
use tre_core::{QrlId, TreCode, TreError};

fn cookie_name(path: &str) -> String {
    format!("__tre_flash_{}", QrlId::from_symbol("flash-path", path).as_str())
}
const MAX_MESSAGE_BYTES: usize = 512;

fn encode(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len() * 2);
    for byte in value.bytes() {
        let _ = write!(encoded, "{byte:02x}");
    }
    encoded
}

fn decode(value: &str) -> Option<String> {
    if value.is_empty() || value.len() > MAX_MESSAGE_BYTES * 2 || value.len() % 2 != 0 {
        return None;
    }
    let bytes = value.as_bytes().chunks_exact(2).map(|pair| {
        let pair = std::str::from_utf8(pair).ok()?;
        u8::from_str_radix(pair, 16).ok()
    }).collect::<Option<Vec<_>>>()?;
    String::from_utf8(bytes).ok()
}

// Flash is untrusted display text. It is escaped by the AOT renderer and
// never used for authorization or exposed as route input.
pub(crate) fn read<S>(req: &Req<S>) -> Option<String> {
    let expected = cookie_name(req.path());
    req.header_str("cookie")?.split(';').find_map(|pair| {
        let (name, value) = pair.trim().split_once('=')?;
        (name == expected).then(|| decode(value)).flatten()
    })
}

fn target_path(redirect: &str) -> Option<&str> {
    let path = redirect.split(['?', '#']).next()?;
    (path.starts_with('/') && !path.starts_with("//")
        && path.len() <= 512
        && path.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.' | b'%' | b'~')
        })).then_some(path)
}

fn secure<S>(req: &Req<S>) -> &'static str {
    if req.header_str("origin").is_some_and(|origin| origin.starts_with("https://")) {
        "; Secure"
    } else {
        ""
    }
}

pub(crate) fn write<S>(
    req: &Req<S>, response: Response, redirect: &str, message: &str,
) -> Result<Response, TreError> {
    let path = target_path(redirect).ok_or_else(|| {
        TreError::from_code(TreCode::Q0303, "flash redirect requires a same-origin application path")
    })?;
    if message.is_empty() || message.len() > MAX_MESSAGE_BYTES {
        return Err(TreError::from_code(TreCode::Q0303, "flash message must be 1–512 bytes"));
    }
    let name = cookie_name(path);
    Ok(response.header("set-cookie", format!(
        "{name}={}; Path={path}; Max-Age=60; HttpOnly; SameSite=Lax{}", encode(message), secure(req)
    )))
}

pub(crate) fn clear<S>(req: &Req<S>, response: Response) -> Response {
    let Some(path) = target_path(req.path()) else { return response };
    let name = cookie_name(path);
    response.header("set-cookie", format!("{name}=; Path={path}; Max-Age=0; HttpOnly; SameSite=Lax"))
}
