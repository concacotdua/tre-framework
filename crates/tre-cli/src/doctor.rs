use std::collections::BTreeSet;
use std::io;
use std::path::Path;

use tre_core::{TemplateAttr, TemplateOp};

const USAGE: &str = "Usage: tre doctor [--env | --no-js] [routes_dir]\n  --env prints executable, CLI/compiler version, driver, and tre.toml pin status.\n  --no-js checks compiled routes for controls that depend on JavaScript. Defaults to src/routes.";

pub(crate) fn run(args: &[String]) -> io::Result<()> {
    if args.is_empty() || matches!(args, [flag] if flag == "--env") {
        let start = Path::new(".");
        return tre_cli::pin::print_diagnostics(start).map_err(io::Error::other);
    }
    let root = match args {
        [flag] if matches!(flag.as_str(), "--help" | "-h") => {
            println!("{USAGE}");
            return Ok(());
        }
        [flag] if flag == "--no-js" => Path::new("src/routes"),
        [flag, root] if flag == "--no-js" && !root.starts_with('-') => Path::new(root),
        _ => return Err(io::Error::new(io::ErrorKind::InvalidInput, USAGE)),
    };
    tre_cli::pin::check_pin(root).map_err(io::Error::other)?;
    let routes = tre_cli::check_project(root).map_err(|errors| {
        for error in errors {
            eprintln!("{}", error.explain());
        }
        io::Error::other("resolve the compiler diagnostics before checking native controls")
    })?;
    if routes.is_empty() {
        return Err(io::Error::other("no page routes found"));
    }

    let mut count = 0;
    for route in &routes {
        let mut findings = BTreeSet::new();
        if let Some(page) = route.output.aot_components.first() {
            inspect(&page.ops, route.output.has_action, &mut findings);
        } else {
            findings.insert("route has no server-rendered page");
        }
        for finding in findings {
            eprintln!("{} ({}): {finding}", route.route_pattern, route.output.module_path);
            count += 1;
        }
    }
    if count > 0 {
        return Err(io::Error::other(format!("{count} native HTML finding(s) across {} routes", routes.len())));
    }
    println!("tre doctor --no-js: {} route(s) passed static checks for native controls", routes.len());
    println!("Verify server actions and persistence in a browser with JavaScript disabled.");
    Ok(())
}

fn inspect(ops: &[TemplateOp], route_has_action: bool, findings: &mut BTreeSet<&'static str>) {
    for op in ops {
        match op {
            TemplateOp::OpenTag { tag, attrs, .. } => {
                let attr = |name: &str| attrs.iter().find(|(key, _)| key == name).map(|(_, value)| value);
                let value = |name: &str| match attr(name) {
                    Some(TemplateAttr::Literal(value)) => Some(value.as_str()),
                    _ => None,
                };
                let click = attrs.iter().any(|(_, attr)| matches!(
                    attr, TemplateAttr::EventQrl { event, .. } if event == "click"
                ));
                if tag == "a" && click && (attr("href").is_none() || matches!(value("href"), Some("" | "#" ))) {
                    findings.insert("click handler on a link has no native destination; add an href");
                }
                if tag == "button" && click && value("type") == Some("button")
                    && attr("commandfor").is_none() && attr("popovertarget").is_none()
                {
                    findings.insert("click-only button needs a native command or a submit action");
                }
                if tag == "form" && value("method").is_some_and(|method| method.eq_ignore_ascii_case("post"))
                    && !route_has_action && (attr("action").is_none() || value("action") == Some(""))
                {
                    findings.insert("same-route POST requires an exported post handler");
                }
            }
            TemplateOp::Conditional { truthy, falsy, .. } => {
                inspect(truthy, route_has_action, findings);
                inspect(falsy, route_has_action, findings);
            }
            TemplateOp::Each { body, .. } => inspect(body, route_has_action, findings),
            TemplateOp::Suspense { fallback, children, .. } => {
                inspect(fallback, route_has_action, findings);
                inspect(children, route_has_action, findings);
            }
            _ => {}
        }
    }
}
