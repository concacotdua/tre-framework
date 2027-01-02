use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

use tre_core::{AotComponent, TemplateAttr, TemplateOp};

const PREFIX: &str = "tre-icon-";
const VIEW_BOX: &str = "0 0 24 24";

#[derive(serde::Deserialize)]
struct Shape {
    tag: String,
    attrs: BTreeMap<String, String>,
}

fn glyphs() -> &'static BTreeMap<String, Vec<Shape>> {
    static GLYPHS: OnceLock<BTreeMap<String, Vec<Shape>>> = OnceLock::new();
    GLYPHS.get_or_init(|| {
        serde_json::from_str(include_str!("icons_glyphs.json"))
            .expect("bundled glyph definitions are valid")
    })
}

fn literal(value: impl Into<String>) -> TemplateAttr {
    TemplateAttr::Literal(value.into())
}

fn open(tag: &str, attrs: Vec<(String, TemplateAttr)>) -> TemplateOp {
    TemplateOp::OpenTag {
        tag: tag.into(),
        attrs,
        self_closing: false,
    }
}

pub(crate) fn lower(bindings: &BTreeMap<String, TemplateAttr>, out: &mut Vec<TemplateOp>) -> bool {
    let Some(TemplateAttr::Literal(name)) = bindings.get("name") else {
        return false;
    };
    if !glyphs().contains_key(name) {
        return false;
    }
    let size = match bindings.get("size") {
        None => "18",
        Some(TemplateAttr::Literal(value))
            if value
                .parse::<u16>()
                .is_ok_and(|size| (1..=256).contains(&size)) =>
        {
            value
        }
        _ => return false,
    };
    let mut attrs: Vec<_> = [
        ("width", size),
        ("height", size),
        ("viewBox", VIEW_BOX),
        ("fill", "none"),
        ("stroke", "currentColor"),
        ("stroke-width", "2"),
        ("stroke-linecap", "round"),
        ("stroke-linejoin", "round"),
        ("focusable", "false"),
    ]
    .into_iter()
    .map(|(key, value)| (key.into(), literal(value)))
    .collect();
    if let Some(class_name) = bindings.get("className") {
        attrs.push(("class".into(), class_name.clone()));
    }
    match bindings.get("label") {
        None => attrs.push(("aria-hidden".into(), literal("true"))),
        Some(TemplateAttr::Literal(label)) if !label.trim().is_empty() => {
            attrs.extend([
                ("role".into(), literal("img")),
                ("aria-label".into(), literal(label)),
            ]);
        }
        _ => return false,
    }
    out.extend([
        open("svg", attrs),
        open(
            "use",
            vec![("href".into(), literal(format!("#{PREFIX}{name}")))],
        ),
        TemplateOp::CloseTag("use".into()),
        TemplateOp::CloseTag("svg".into()),
    ]);
    true
}

pub(crate) fn has_icons(page: &AotComponent) -> bool {
    let mut used = BTreeSet::new();
    collect(&page.ops, &mut used);
    !used.is_empty()
}

/// Emits only used built-in symbols once inside the composed route container.
pub fn insert_sprite(page: &mut AotComponent) {
    let mut used = BTreeSet::new();
    collect(&page.ops, &mut used);
    if used.is_empty() {
        return;
    }
    let mut ops = vec![open(
        "svg",
        [
            ("width", "0"),
            ("height", "0"),
            ("style", "position:absolute"),
            ("aria-hidden", "true"),
            ("focusable", "false"),
            ("data-tre-icon-sprite", ""),
        ]
        .into_iter()
        .map(|(key, value)| (key.into(), literal(value)))
        .collect(),
    )];
    for name in used {
        ops.push(open(
            "symbol",
            vec![
                ("id".into(), literal(format!("{PREFIX}{name}"))),
                ("viewBox".into(), literal(VIEW_BOX)),
            ],
        ));
        for shape in &glyphs()[name] {
            ops.push(open(
                &shape.tag,
                shape
                    .attrs
                    .iter()
                    .map(|(key, value)| (key.clone(), literal(value)))
                    .collect(),
            ));
            ops.push(TemplateOp::CloseTag(shape.tag.clone()));
        }
        ops.push(TemplateOp::CloseTag("symbol".into()));
    }
    ops.push(TemplateOp::CloseTag("svg".into()));
    page.ops.splice(..0, ops);
}

fn collect<'a>(ops: &'a [TemplateOp], used: &mut BTreeSet<&'a str>) {
    for op in ops {
        match op {
            TemplateOp::OpenTag { tag, attrs, .. } if tag == "use" => {
                for (key, value) in attrs {
                    if let ("href", TemplateAttr::Literal(href)) = (key.as_str(), value) {
                        if let Some(name) = href
                            .strip_prefix('#')
                            .and_then(|id| id.strip_prefix(PREFIX))
                        {
                            if glyphs().contains_key(name) {
                                used.insert(name);
                            }
                        }
                    }
                }
            }
            TemplateOp::Conditional { truthy, falsy, .. } => {
                collect(truthy, used);
                collect(falsy, used);
            }
            TemplateOp::Each { body, .. } | TemplateOp::LiveRegion { children: body, .. } => {
                collect(body, used)
            }
            TemplateOp::Suspense {
                fallback, children, ..
            } => {
                collect(fallback, used);
                collect(children, used);
            }
            _ => {}
        }
    }
}
