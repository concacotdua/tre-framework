use serde_json::{Map, Value};
use tre_router::FormFields;
use tre_ssr::AotRenderContext;

pub(crate) fn take_id(fields: &mut FormFields) -> Option<String> {
    let id = fields.get("__tre_form")?;
    let mut segments = id.strip_prefix("tre-c_")?.split('-');
    let module = segments.next()?;
    let valid = module.len() == 16 && module.bytes().all(|byte| byte.is_ascii_hexdigit())
        && segments.clone().next().is_some()
        && segments.next().is_some_and(|segment| !segment.is_empty() && segment.bytes().all(|byte| byte.is_ascii_digit()))
        && segments.next().is_none_or(|segment| {
            segment.strip_prefix('r').is_some_and(|key| key.len() == 16 && key.bytes().all(|byte| byte.is_ascii_hexdigit()))
        })
        && segments.next().is_none();
    if !valid || id.len() > 128 {
        return None;
    }
    fields.remove("__tre_form")
}

pub(crate) fn apply(
    ctx: &mut AotRenderContext,
    id: &str,
    fields: &FormFields,
    error: Option<&str>,
    errors: Option<&Map<String, Value>>,
) {
    let prefix = format!("form.{id}");
    for (name, value) in fields {
        ctx.dynamics.insert(format!("{prefix}.draft.{name}"), value.clone());
    }
    if let Some(message) = error.filter(|message| !message.is_empty()) {
        ctx.dynamics.insert(format!("{prefix}.error"), message.to_owned());
    }
    if let Some(errors) = errors {
        for (name, value) in errors {
            if let Some(message) = value.as_str().filter(|message| !message.is_empty()) {
                ctx.dynamics.insert(format!("{prefix}.errors.{name}"), message.to_owned());
            }
        }
    }
}
