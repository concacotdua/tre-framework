use serde::{Deserialize, Serialize};

/// Segment inside an interpolated string attribute such as ``href={`/tasks/${task.id}`}``.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TemplatePart {
    Literal(String),
    Expr(String),
}

/// Attribute value in an AOT-compiled JSX template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TemplateAttr {
    /// Static string literal attribute (`class="btn"`, `method="POST"`).
    Literal(String),
    /// Resumable event binding (`tre:on="click:c_xxx#0,1"`).
    EventQrl {
        event: String,
        qrl_id: String,
        captures: Vec<String>,
    },
    /// Dynamic expression placeholder resolved from SSR context props.
    DynamicExpr(String),
    /// Interpolated template literal attribute.
    Template(Vec<TemplatePart>),
    /// Conditional attribute (``class={props.ok ? "a" : "b"}`` or ``disabled={!props.ready}``).
    /// A `None` branch omits the attribute from rendered HTML.
    Conditional {
        cond_key: String,
        truthy: Option<Box<TemplateAttr>>,
        falsy: Option<Box<TemplateAttr>>,
    },
}

/// Zero-JS Ahead-of-Time SSR template operation compiled from `.tsx` JSX AST.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TemplateOp {
    OpenTag {
        tag: String,
        attrs: Vec<(String, TemplateAttr)>,
        self_closing: bool,
    },
    CloseTag(String),
    Text(String),
    /// Fine-grained signal text binding (`<span tre:t="slot">initial</span>`).
    SignalText {
        slot: u32,
        symbol: String,
        default_text: String,
    },
    /// Live signal text binding (`<span tre:live="topic">initial</span>`).
    LiveText {
        topic: String,
        default_text: String,
    },
    /// Dynamic expression evaluated against SSR render props (`{props.title}`).
    DynamicText(String),
    /// Conditional branch (`{props.error && <p>...</p>}` or `{props.ok ? <A/> : <B/>}`).
    Conditional {
        cond_key: String,
        truthy: Vec<TemplateOp>,
        falsy: Vec<TemplateOp>,
    },
    /// List iteration (`{props.tasks.map((task) => <li>{task.title}</li>)}`).
    Each {
        list_key: String,
        item_var: String,
        body: Vec<TemplateOp>,
    },
    /// Layout or local component children insertion point (`<Slot />`).
    Slot,
    /// Public SSR fragment subscribed to independently of the page shell.
    LiveRegion {
        id: String,
        topic: String,
        fallback_refresh: Option<u16>,
        children: Vec<TemplateOp>,
    },
    /// Async `<Suspense>` streaming boundary.
    Suspense {
        slot_id: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        loader: Option<String>,
        fallback: Vec<TemplateOp>,
        children: Vec<TemplateOp>,
    },
}

/// A compiled AOT JSX component ready for both zero-JS interpretation in `tre-ssr`
/// and standalone Rust code generation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AotComponent {
    pub name: String,
    pub qrl_id: String,
    pub signal_slots: Vec<String>,
    #[serde(default)]
    pub signal_defaults: std::collections::BTreeMap<u32, crate::SnapshotValue>,
    pub ops: Vec<TemplateOp>,
}

impl AotComponent {
    pub fn deferred_slots(&self) -> Result<std::collections::BTreeMap<&str, u32>, crate::TreError> {
        use std::collections::{BTreeMap, BTreeSet};

        fn check<'a>(
            ops: &'a [TemplateOp],
            nested: bool,
            names: &mut BTreeMap<&'a str, u32>,
            ids: &mut BTreeSet<u32>,
        ) -> Result<(), crate::TreError> {
            use crate::{TreCode, TreError};
            for op in ops {
                match op {
                    TemplateOp::Suspense { slot_id, loader, fallback, children } => {
                        if let Some(name) = loader {
                            if nested || names.insert(name, *slot_id).is_some() || !ids.insert(*slot_id) {
                                return Err(TreError::from_code(TreCode::Q0104, format!(
                                    "deferred panel `{name}` must occur once outside loops, conditions and other boundaries"
                                )));
                            }
                        }
                        check(fallback, true, names, ids)?;
                        check(children, true, names, ids)?;
                    }
                    TemplateOp::Each { body, .. } => check(body, true, names, ids)?,
                    TemplateOp::Conditional { truthy, falsy, .. } => {
                        check(truthy, true, names, ids)?;
                        check(falsy, true, names, ids)?;
                    }
                    _ => {}
                }
            }
            Ok(())
        }

        let mut names = BTreeMap::new();
        check(&self.ops, false, &mut names, &mut BTreeSet::new())?;
        if names.len() > 8 {
            return Err(crate::TreError::from_code(crate::TreCode::Q0104, "a route supports at most eight deferred panels"));
        }
        Ok(names)
    }

    /// Wraps `child` inside `self` by replacing every [`TemplateOp::Slot`] in `self.ops`
    /// with `child.ops` and preserving independent signal slots/defaults.
    pub fn wrap_child(&self, child: &AotComponent) -> AotComponent {
        let offset = self.signal_slots.len() as u32;
        let mut signal_slots = self.signal_slots.clone();
        let mut signal_defaults = self.signal_defaults.clone();
        let mut rename_map = std::collections::BTreeMap::new();

        for (i, name) in child.signal_slots.iter().enumerate() {
            let new_slot = offset + i as u32;
            let unique_name = if signal_slots.iter().any(|existing| existing == name) {
                format!("__tre_c{i}_{name}")
            } else {
                name.clone()
            };
            if unique_name != *name {
                rename_map.insert(name.clone(), unique_name.clone());
            }
            signal_slots.push(unique_name);
            if let Some(default_val) = child.signal_defaults.get(&(i as u32)) {
                signal_defaults.insert(new_slot, default_val.clone());
            }
        }

        let shifted_child_ops = if offset == 0 && rename_map.is_empty() {
            child.ops.clone()
        } else {
            shift_ops(&child.ops, offset, &rename_map)
        };

        let ops = substitute_slot(&self.ops, &shifted_child_ops);
        AotComponent {
            name: child.name.clone(),
            qrl_id: child.qrl_id.clone(),
            signal_slots,
            signal_defaults,
            ops,
        }
    }
}

fn shift_ops(
    ops: &[TemplateOp],
    offset: u32,
    renames: &std::collections::BTreeMap<String, String>,
) -> Vec<TemplateOp> {
    ops.iter()
        .map(|op| match op {
            TemplateOp::OpenTag {
                tag,
                attrs,
                self_closing,
            } => TemplateOp::OpenTag {
                tag: tag.clone(),
                attrs: attrs
                    .iter()
                    .map(|(k, v)| match v {
                        TemplateAttr::EventQrl {
                            event,
                            qrl_id,
                            captures,
                        } => (
                            k.clone(),
                            TemplateAttr::EventQrl {
                                event: event.clone(),
                                qrl_id: qrl_id.clone(),
                                captures: captures
                                    .iter()
                                    .map(|c| renames.get(c).cloned().unwrap_or_else(|| c.clone()))
                                    .collect(),
                            },
                        ),
                        other => (k.clone(), other.clone()),
                    })
                    .collect(),
                self_closing: *self_closing,
            },
            TemplateOp::SignalText {
                slot,
                symbol,
                default_text,
            } => TemplateOp::SignalText {
                slot: slot + offset,
                symbol: renames.get(symbol).cloned().unwrap_or_else(|| symbol.clone()),
                default_text: default_text.clone(),
            },
            TemplateOp::Conditional {
                cond_key,
                truthy,
                falsy,
            } => TemplateOp::Conditional {
                cond_key: cond_key.clone(),
                truthy: shift_ops(truthy, offset, renames),
                falsy: shift_ops(falsy, offset, renames),
            },
            TemplateOp::Each {
                list_key,
                item_var,
                body,
            } => TemplateOp::Each {
                list_key: list_key.clone(),
                item_var: item_var.clone(),
                body: shift_ops(body, offset, renames),
            },
            TemplateOp::Suspense {
                slot_id,
                loader,
                fallback,
                children,
            } => TemplateOp::Suspense {
                slot_id: *slot_id,
                loader: loader.clone(),
                fallback: shift_ops(fallback, offset, renames),
                children: shift_ops(children, offset, renames),
            },
            other => other.clone(),
        })
        .collect()
}

fn substitute_slot(ops: &[TemplateOp], replacement: &[TemplateOp]) -> Vec<TemplateOp> {
    let mut out = Vec::with_capacity(ops.len());
    for op in ops {
        match op {
            TemplateOp::Slot => out.extend(replacement.iter().cloned()),
            TemplateOp::Conditional {
                cond_key,
                truthy,
                falsy,
            } => out.push(TemplateOp::Conditional {
                cond_key: cond_key.clone(),
                truthy: substitute_slot(truthy, replacement),
                falsy: substitute_slot(falsy, replacement),
            }),
            TemplateOp::Each {
                list_key,
                item_var,
                body,
            } => out.push(TemplateOp::Each {
                list_key: list_key.clone(),
                item_var: item_var.clone(),
                body: substitute_slot(body, replacement),
            }),
            TemplateOp::Suspense {
                slot_id,
                loader,
                fallback,
                children,
            } => out.push(TemplateOp::Suspense {
                slot_id: *slot_id,
                loader: loader.clone(),
                fallback: substitute_slot(fallback, replacement),
                children: substitute_slot(children, replacement),
            }),
            other => out.push(other.clone()),
        }
    }
    out
}
