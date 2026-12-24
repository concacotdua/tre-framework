//! Request-driven page and form boundaries on Giong.

use std::collections::BTreeMap;
use std::future::Future;
use std::rc::Rc;

use giong_web::{Req, Response, Router};
use tre_core::{TreCode, TreError};

use crate::{header_str, parse_action_fields, tre_error_response, verify_same_origin};

pub type FormFields = BTreeMap<String, String>;

/// Adds a typed, request-scoped loader and renderer to a Giong GET route.
pub fn route_page<S, Data, Load, Loaded, Render>(
    router: Router<S>,
    pattern: &str,
    load: Load,
    render: Render,
) -> Router<S>
where
    S: 'static,
    Data: 'static,
    Load: Fn(Req<S>) -> Loaded + 'static,
    Loaded: Future<Output = Result<Data, TreError>> + 'static,
    Render: Fn(Data) -> Result<Response, TreError> + 'static,
{
    let render = Rc::new(render);
    router.get(pattern, move |req| {
        let loaded = load(req);
        let render = render.clone();
        async move {
            let response = loaded.await.and_then(|data| render(data));
            Ok(response.unwrap_or_else(|error| tre_error_response(&error)))
        }
    })
}

/// Adds a progressive form endpoint. Actions run after the origin, media
/// type, size and field decoding checks pass. Validated HTML and redirect
/// responses are application-owned.
pub fn route_form_action<S, Action, Submitted>(
    router: Router<S>,
    pattern: &str,
    max_body_bytes: usize,
    action: Action,
) -> Router<S>
where
    S: 'static,
    Action: Fn(Req<S>, FormFields) -> Submitted + 'static,
    Submitted: Future<Output = Result<Response, TreError>> + 'static,
{
    let action = Rc::new(action);
    router.post(pattern, move |req| {
        let action = action.clone();
        async move {
            let fetch_site = header_str(&req, "sec-fetch-site");
            if fetch_site == Some("cross-site") || (
                fetch_site != Some("same-origin")
                    && req.header("origin").is_none()
                    && req.header("referer").is_none()
            ) {
                return Ok(tre_error_response(&TreError::from_code(
                    TreCode::Q0303,
                    "form submission requires a same-origin request",
                )));
            }
            if let Err(error) = verify_same_origin(&req) {
                return Ok(tre_error_response(&error));
            }
            if req.body().len() > max_body_bytes {
                return Ok(Response::new(413));
            }
            let content_type = header_str(&req, "content-type").unwrap_or_default();
            let media_type = content_type.split(';').next().unwrap_or_default().trim();
            if !media_type.eq_ignore_ascii_case("application/x-www-form-urlencoded") {
                return Ok(Response::new(415));
            }
            let fields = match parse_action_fields(&req) {
                Ok(fields) => fields,
                Err(error) => return Ok(tre_error_response(&error)),
            };
            let response = action(req, fields).await;
            Ok(response.unwrap_or_else(|error| tre_error_response(&error)))
        }
    })
}
