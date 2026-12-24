use super::{percent_decode_form_component, postgres_deadline, query_pg, route_profile,
    AotRenderContext, HostOpError, HostOpPayload, Req, FULL_RENDER_QUERY};
use tre_compiler::loader_plan::{NativeInput, NativeOutput, NativeProp, NativeRead};
use tre_router::postgres::{Pool, Row};

pub(super) enum Outcome<'a> {
    Context(AotRenderContext),
    Resume(Prefetched<'a>),
    UseJs,
}

pub(super) struct Prefetched<'a> {
    plan: &'a NativeRead,
    parameter: String,
    rows: Result<Vec<Row>, HostOpError>,
}

impl Prefetched<'_> {
    pub(super) fn resume(
        self,
        one: bool,
        host: &HostOpPayload<'_>,
    ) -> Option<Result<Vec<Row>, HostOpError>> {
        let [parameter] = host.params.as_array()?.as_slice() else { return None };
        (one == matches!(self.plan.output, NativeOutput::One)
            && self.plan.sql == host.sql
            && parameter.as_str()? == self.parameter).then_some(self.rows)
    }
}

pub(super) async fn load<'a, S>(
    plan: &'a NativeRead,
    req: &Req<S>,
    db: Option<&Pool>,
    profile: Option<&route_profile::RouteProfile>,
) -> Outcome<'a> {
    let deadline = postgres_deadline();
    let Some(parameter) = route_profile::measure_sync(profile.map(|p| &p.bridge), || argument(&plan.input, req)) else {
        return Outcome::UseJs;
    };
    let rows = query_pg(db, deadline, &plan.sql, &[&parameter], profile).await;
    if let Ok(rows) = &rows {
        let context = route_profile::measure_sync(profile.map(|p| &p.aot_context), || project(&plan.output, &parameter, rows));
        if let Some(context) = context {
            if let Some(profile) = profile {
                profile.native_projection.set(true);
                profile.native_read.set(true);
            }
            return Outcome::Context(context);
        }
    }
    // The continuation receives the original result or error. In particular a
    // non-text result must never cause a second SQL operation to be sent.
    Outcome::Resume(Prefetched { plan, parameter, rows })
}

fn argument<S>(input: &NativeInput, req: &Req<S>) -> Option<String> {
    match input {
        NativeInput::TrimmedQuery { name, limit } => {
            let mut value = String::new();
            if name != FULL_RENDER_QUERY {
                for pair in req.query_string().unwrap_or("").split('&').filter(|p| !p.is_empty()) {
                    let (key, raw) = pair.split_once('=').unwrap_or((pair, ""));
                    if key == name || (key.bytes().any(|b| matches!(b, b'%' | b'+')) && percent_decode_form_component(key) == *name) {
                        value = percent_decode_form_component(raw);
                    }
                }
            }
            if !value.is_ascii() {
                return None; // JS length/slice count UTF-16 code units.
            }
            let trimmed = value.trim_matches(|c: char| matches!(c, ' ' | '\t'..='\r'));
            Some(trimmed[..trimmed.len().min(*limit)].to_owned())
        }
        NativeInput::Slug { name, max_tail } => {
            let slug = req.param_raw(name).ok()?;
            let (first, tail) = slug.as_bytes().split_first()?;
            (first.is_ascii_lowercase() && (1..=*max_tail).contains(&tail.len())
                && tail.iter().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-'))
                .then(|| slug.to_owned())
        }
    }
}

fn project(output: &NativeOutput, parameter: &str, rows: &[Row]) -> Option<AotRenderContext> {
    let mut context = AotRenderContext::default();
    let rows = super::pg_bridge::text_render_rows(rows)?;
    match output {
        NativeOutput::One => {
            let row = rows.into_iter().next()?;
            context.dynamics.extend(row.into_iter().map(|(key, value)| (format!("props.{key}"), value)));
        }
        NativeOutput::List { field, props } => {
            let present = !rows.is_empty();
            for (field, value) in props {
                let text = match value {
                    NativeProp::Input => parameter,
                    NativeProp::Text(value) => value,
                    NativeProp::ByPresence { present: value, .. } if present => value,
                    NativeProp::ByPresence { empty, .. } => empty,
                };
                context.dynamics.insert(format!("props.{field}"), text.to_owned());
            }
            context.lists.insert(format!("props.{field}"), rows);
        }
    }
    Some(context)
}
