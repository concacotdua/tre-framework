use tre_compiler::compile_module;
use tre_core::TreCode;

#[test]
fn compiles_valid_component_and_splits_qrl_chunks() {
    let src = r#"
import { component$, useSignal } from '@tre/city';

export const Counter = component$(() => {
  const count = useSignal(0);
  return <button onClick$={() => { count.value++; }}>{count.value}</button>;
});
"#;

    let out = compile_module("src/routes/index.tsx", src).expect("should compile");
    assert_eq!(out.qrl_chunks.len(), 2);
    assert!(out.qrl_chunks[0].id.as_str().starts_with("c_"));
    let click_chunk = out
        .qrl_chunks
        .iter()
        .find(|c| c.symbol.starts_with("onClick$"))
        .expect("click qrl");
    assert_eq!(click_chunk.captures, vec!["count".to_string()]);
    assert!(click_chunk.code.contains("useLexicalScope()"));
}

#[test]
fn maps_a_wrapped_event_to_original_utf16_coordinates() {
    let source = concat!(
        "export const Counter = component$(() => {\r\n",
        "  const count = useSignal(0);\r\n",
        "  return <button onClick$={() => {\r\n",
        "    count.value++; const plant = \"🌿\"; throw new Error(plant);\r\n",
        "  }}>Run</button>;\r\n",
        "});\r\n",
    );
    let path = "src/routes/counter.tsx";
    let production = compile_module(path, source).unwrap();
    let dev = tre_compiler::compile_module_with_source_maps(path, source, |_, _| unreachable!(), true).unwrap();
    let plain = production.qrl_chunks.iter().find(|q| q.symbol.starts_with("onClick$")).unwrap();
    let mapped = dev.qrl_chunks.iter().find(|q| q.id == plain.id).unwrap();
    assert_eq!(mapped.code, plain.code);
    assert!(plain.source_map.is_none());

    let map = oxc_sourcemap::SourceMap::from_json_string(mapped.source_map.as_deref().unwrap()).unwrap();
    let lookup = map.generate_lookup_table();
    let before = &mapped.code[..mapped.code.find("new Error").unwrap()];
    let generated_line = before.bytes().filter(|byte| *byte == b'\n').count() as u32;
    let generated_column = before.rsplit('\n').next().unwrap().encode_utf16().count() as u32;
    let token = map.lookup_token(&lookup, generated_line, generated_column).unwrap();
    let original_line = source.lines().nth(3).unwrap();
    let original_column = original_line[..original_line.find("new Error").unwrap()].encode_utf16().count() as u32;
    assert_eq!((token.get_src_line(), token.get_src_col()), (3, original_column));
    assert_eq!(map.get_source(token.get_source_id().unwrap()), Some(path));
}

#[test]
fn rejects_server_secret_or_db_pool_capture_with_tre_q0101() {
    let src = r#"
import { pgPool } from 'giong-postgres';

export const SecretLeak = component$(() => {
  const apiSecret = "top-secret";
  return <button onClick$={() => {
    console.log(pgPool, apiSecret, process.env.KEY);
  }}>Leak</button>;
});
"#;

    let errs = compile_module("src/routes/leak.tsx", src).unwrap_err();
    assert!(
        errs.iter().any(|e| e.code == TreCode::Q0101),
        "expected TRE-Q0101, got {errs:?}"
    );
    assert!(errs.iter().all(|e| e.location.is_some()));
}

#[test]
fn rejects_non_serializable_captures_with_tre_q0102() {
    let src = r#"
class SessionClient {}
function helperFn() { return 1; }

export const BadCapture = component$(() => {
  const client = new SessionClient();
  const pending = new Promise(() => {});
  return <button onClick$={() => {
    console.log(client, pending, helperFn);
  }}>Fail</button>;
});
"#;

    let errs = compile_module("src/routes/bad.tsx", src).unwrap_err();
    let q0102_count = errs.iter().filter(|e| e.code == TreCode::Q0102).count();
    assert!(q0102_count >= 3, "expected >=3 TRE-Q0102 errors, got {errs:?}");
}

#[test]
fn narrows_object_capture_to_accessed_fields_only() {
    let src = r#"
export const Profile = component$(() => {
  const user = { id: 42, name: "Ada", internalSecretHash: "xyz" };
  return <button onClick$={() => {
    console.log(user.id, user.name);
  }}>Greet</button>;
});
"#;

    let out = compile_module("src/routes/profile.tsx", src).expect("should compile");
    let click = out
        .qrl_chunks
        .iter()
        .find(|c| c.symbol.starts_with("onClick$"))
        .expect("click qrl");

    assert_eq!(
        click.captures,
        vec!["user.id".to_string(), "user.name".to_string()]
    );
    assert_eq!(click.narrowed_from, vec!["user".to_string()]);
    assert!(click.code.contains("const [user_id, user_name] = useLexicalScope()"));
    assert!(out.notices.iter().any(|n| n.code == TreCode::Q0103));
}

#[test]
fn tracks_loader_action_live_signal_and_wasm_boundaries() {
    let src = r#"
export const useUsers = routeLoader$(async () => []);
export const useSave = routeAction$(async () => ({ ok: true }));

export const Page = component$(() => {
  const live = useLiveSignal$('metrics:cpu');
  const heavy = wasm$(() => 42);
  return <div>{live.value}</div>;
});
"#;

    let out = compile_module("src/routes/dash.tsx", src).expect("should compile");
    assert!(out.has_loader);
    assert!(out.has_action);
    assert_eq!(out.live_topics, vec!["metrics:cpu".to_string()]);
    assert!(out.qrl_chunks.iter().any(|c| c.is_wasm));
}

#[test]
fn strips_typescript_and_lowers_jsx_to_aot_template_and_rust_ssr() {
    let src = r#"
export const App = component$(() => {
  const count = useSignal(0);
  const cpu = useLiveSignal$('metrics:cpu');
  return (
    <main class="shell">
      <button onClick$={(ev: MouseEvent): void => { count.value++; }}>{count.value}</button>
      <Suspense fallback={<p>Loading...</p>}>
        <span>{cpu.value}</span>
      </Suspense>
    </main>
  );
});
"#;

    let out = compile_module("src/routes/aot.tsx", src).expect("compile");
    let click = out
        .qrl_chunks
        .iter()
        .find(|c| c.symbol.starts_with("onClick$"))
        .expect("click");
    // TypeScript annotations must be stripped in emitted client JS chunk!
    assert!(!click.code.contains(": MouseEvent"), "TS annotation leaked: {}", click.code);
    assert!(!click.code.contains(": void"), "TS return type leaked: {}", click.code);
    assert!(click.code.contains("useLexicalScope()"));

    // AOT component IR & Rust SSR codegen must be emitted!
    assert_eq!(out.aot_components.len(), 1);
    let ops_dbg = format!("{:?}", out.aot_components[0].ops);
    assert!(ops_dbg.contains("EventQrl"));
    assert!(ops_dbg.contains("SignalText"));
    assert!(ops_dbg.contains("Suspense"));
    assert!(ops_dbg.contains("LiveText"));
    assert!(out.rust_ssr_code.contains("pub fn render_component__0"));
    assert!(out.rust_ssr_code.contains("w.signal_text(0"));
}

#[test]
fn rejects_nonliteral_signal_initializers_with_a_source_location() {
    let src = "export const Page = component$(() => {\n  const n = useSignal(1 + 2);\n  return <p>{n.value}</p>;\n});";
    let errors = compile_module("signals.tsx", src).unwrap_err();
    let error = errors.iter().find(|error| error.what.contains("AOT initializer")).unwrap();
    assert_eq!(error.code, TreCode::Q0104);
    assert!(error.what.contains("`n`"));
    assert!(error.location.as_deref().unwrap().starts_with("signals.tsx:2:"));
}

#[test]
fn nested_component_declarations_keep_separate_slots_and_defaults() {
    use tre_core::SnapshotValue;
    let src = r#"
export const Outer = component$(() => {
    const Inner = component$(() => {
        const count = useSignal(5);
        const label = useSignal("inner");
        return <p>{label.value}{count.value}</p>;
    });
    const count = useSignal(42);
    return <p>{count.value}</p>;
});
"#;
    let output = compile_module("nested.tsx", src).expect("independent templates");
    assert_eq!(output.aot_components.len(), 2);
    let outer = output.aot_components.iter().find(|component| component.signal_slots.len() == 1).unwrap();
    let inner = output.aot_components.iter().find(|component| component.signal_slots.len() == 2).unwrap();
    assert_eq!(outer.signal_slots, ["count"]);
    assert_eq!(outer.signal_defaults.get(&0), Some(&SnapshotValue::I64(42)));
    assert_eq!(inner.signal_slots, ["count", "label"]);
    assert_eq!(inner.signal_defaults.get(&0), Some(&SnapshotValue::I64(5)));
    assert_eq!(inner.signal_defaults.get(&1), Some(&SnapshotValue::String("inner".into())));
}

#[test]
fn reports_unsupported_tsx_instead_of_emitting_placeholders() {
    for (jsx, message) in [
        ("<main>{items.map((item) => <p>{item}</p>)}</main>", "JSX expression"),
        ("<main>{ready ? <p>Ready</p> : null}</main>", "JSX expression"),
        ("<main><Child /></main>", "nested JSX component"),
        ("<main {...props} />", "JSX spread attribute"),
        ("<main class={chooseClass()} />", "JSX attribute expression"),
    ] {
        let src = format!("export const Page = component$(() => ({jsx}));");
        let errors = compile_module("unsupported.tsx", &src).unwrap_err();
        assert!(errors.iter().any(|error| error.code == TreCode::Q0104
            && error.what.contains(message)
            && error.location.as_deref().is_some_and(|loc| loc.starts_with("unsupported.tsx:1:"))));
    }
}

#[test]
fn lowers_props_conditionals_loops_and_template_attrs_to_aot_ops() {
    use tre_core::{TemplateAttr, TemplateOp, TemplatePart};
    let src = r#"
export const Board = component$((props: { error?: string; ready: boolean; tasks: Array<{ id: number; title: string }> }) => (
    <main>
        {props.error && <p role="alert">{props.error}</p>}
        {props.ready ? <span class="ok">Ready</span> : <span class="wait">Wait</span>}
        <ul id="tasks">
            {props.tasks.map((task) => (
                <li key={task.id}>
                    <a href={`/tasks/${task.id}`}>{task.title}</a>
                </li>
            ))}
        </ul>
    </main>
));
"#;
    let output = compile_module("board.tsx", src).expect("compile board");
    let ops = &output.aot_components[0].ops;
    assert!(ops.iter().any(|op| matches!(op, TemplateOp::Conditional { cond_key, falsy, .. } if cond_key == "props.error" && falsy.is_empty())));
    assert!(ops.iter().any(|op| matches!(op, TemplateOp::Conditional { cond_key, truthy, falsy } if cond_key == "props.ready" && !truthy.is_empty() && !falsy.is_empty())));
    let each = ops.iter().find_map(|op| match op {
        TemplateOp::Each { list_key, item_var, body } => Some((list_key, item_var, body)),
        _ => None,
    }).expect("Each op");
    assert_eq!(each.0, "props.tasks");
    assert_eq!(each.1, "task");
    assert!(matches!(&each.2[0], TemplateOp::OpenTag { tag, attrs, .. } if tag == "li" && !attrs.iter().any(|(k, _)| k == "key")));
    assert!(each.2.iter().any(|op| matches!(
        op,
        TemplateOp::OpenTag { tag, attrs, .. }
            if tag == "a" && attrs.iter().any(|(k, v)| k == "href" && matches!(v, TemplateAttr::Template(parts) if parts == &[TemplatePart::Literal("/tasks/".into()), TemplatePart::Expr("task.id".into())]))
    )));
}

#[test]
fn inlines_local_components_slots_unary_comparisons_and_extracts_js_handlers() {
    use tre_core::{TemplateAttr, TemplateOp};
    let src = r#"
export const loader = routeLoader$(({ query }: { query: { q?: string } }) => ({
    q: query.q || "",
    ready: true,
    tasks: [],
}));

export const action = routeAction$(({ fields }: { fields: { title?: string } }) => {
    if (!fields.title) return { status: 422, error: "Empty" };
    return { redirect: "/" };
});

function Card(props: { tone: string; children?: unknown }) {
    return <section class={props.tone}><Slot /></section>;
}

const Badge = (p: { label: string }) => <span class="badge">{p.label}</span>;

export const Page = component$((props: { error?: string; ready: boolean; tasks: Array<{ title: string }> }) => (
    <main>
        <Card tone={props.error ? "err" : "ok"}>
            {props.tasks.length === 0 && <p>Empty</p>}
            {!props.error && <Badge label="Healthy" />}
            <button disabled={!props.ready} aria-invalid={props.error ? "true" : undefined}>Save</button>
        </Card>
    </main>
));
"#;
    let output = compile_module("app.tsx", src).expect("compile app");
    assert!(output.js_loader.as_deref().is_some_and(|code| code.contains("tasks")));
    assert!(output.js_action.as_deref().is_some_and(|code| code.contains("redirect")));
    let ops = &output.aot_components[0].ops;
    assert!(ops.iter().any(|op| matches!(op, TemplateOp::OpenTag { tag, .. } if tag == "section")));
    assert!(ops.iter().any(|op| matches!(op, TemplateOp::Conditional { cond_key, .. } if cond_key == "props.tasks.length === 0")));
    assert!(ops.iter().any(|op| matches!(op, TemplateOp::Conditional { cond_key, .. } if cond_key == "!props.error")));
    assert!(ops.iter().any(|op| matches!(
        op,
        TemplateOp::OpenTag { tag, attrs, .. }
            if tag == "button" && attrs.iter().any(|(k, v)| k == "aria-invalid" && matches!(v, TemplateAttr::Conditional { falsy: None, .. }))
    )));
}

#[test]
fn compiles_giong_first_tsx_syntax_with_verbs_signals_live_and_directives() {
    use tre_core::{TemplateAttr, TemplateOp};
    let src = r#"
export async function get(ctx: GiongCtx) {
    return { title: "Giong", items: [{ id: "1", name: "IoUring" }] };
}

export async function post(ctx: GiongCtx) {
    return { redirect: "/" };
}

export const mcp = tool("add_item", {
    description: "Add an item",
    schema: { title: "string", priority: "number?" },
    run: async (_ctx, args) => args,
});

export const extraTools = [
    tool("clear_items", {
        description: "Clear items",
        run: async () => ({ cleared: true }),
    }),
];

export default function Board(props: { title: string; items: Array<{ id: string; name: string }> }) {
    const count = signal(0);
    const closed = signal(true);
    const online = live("board:online", "42");
    return (
        <main>
            <h1>{props.title} ({online})</h1>
            <button bind:disabled={closed} on:click={() => { count.value++; }}>{count}</button>
            <defer fallback={<p>Loading...</p>}>
                <ul>{props.items.map((it) => <li>{it.name}</li>)}</ul>
            </defer>
        </main>
    );
}
"#;
    let out = compile_module("giong-board.tsx", src).expect("compile giong-first");
    assert!(out.has_loader);
    assert!(out.has_action);
    assert!(out.js_loader.as_deref().is_some_and(|s| s.contains("IoUring")));
    assert!(out.js_action.as_deref().is_some_and(|s| s.contains("redirect")));
    assert_eq!(out.live_topics, vec!["board:online".to_string()]);
    assert_eq!(out.mcp_tools.len(), 2);
    assert_eq!(out.mcp_tools[0].name, "add_item");
    assert_eq!(out.mcp_tools[0].description, "Add an item");
    assert_eq!(
        out.mcp_tools[0].input_schema,
        Some(serde_json::json!({
            "type": "object",
            "properties": {
                "title": { "type": "string" },
                "priority": { "type": "number" }
            },
            "required": ["title"]
        }))
    );
    assert_eq!(out.mcp_tools[1].name, "clear_items");

    let comp = &out.aot_components[0];
    assert_eq!(comp.signal_slots, vec!["count".to_string(), "closed".to_string()]);
    assert!(comp.ops.iter().any(|op| matches!(op, TemplateOp::LiveText { topic, default_text } if topic == "board:online" && default_text == "42")));
    assert!(comp.ops.iter().any(|op| matches!(op, TemplateOp::SignalText { slot: 0, .. })));
    assert!(comp.ops.iter().any(|op| matches!(op, TemplateOp::Suspense { .. })));
    assert!(comp.ops.iter().any(|op| matches!(
        op,
        TemplateOp::OpenTag { tag, attrs, .. }
            if tag == "button"
                && attrs.iter().any(|(k, v)| k == "tre:a" && matches!(v, TemplateAttr::Literal(s) if s == "1:disabled"))
                && attrs.iter().any(|(k, v)| k == "disabled" && matches!(v, TemplateAttr::Literal(s) if s.is_empty()))
                && attrs.iter().any(|(k, v)| k == "tre:on" && matches!(v, TemplateAttr::EventQrl { event, .. } if event == "click"))
    )));

    // Verify capture safety still blocks leaking `get` into `on:click`.
    let leak_src = r#"
export async function get() { return { ok: true }; }
export default function Bad() {
    return <button on:click={() => console.log(get)}>Leak</button>;
}
"#;
    let errs = compile_module("leak-giong.tsx", leak_src).unwrap_err();
    assert!(errs.iter().any(|e| e.code == TreCode::Q0101));
}
#[test]
fn rejects_unbound_duplicate_and_repeated_deferred_panels() {
    for (source, diagnostic) in [
        (r#"export default function Page() { return <defer name="activity"><p>Ready</p></defer> }"#, "has no loader"),
        (r#"export const stream = { detail: () => ({}) }; export default function Page() { return <main/> }"#, "has no matching deferred panel"),
        (r#"export const stream = { detail: () => ({}) }; export default function Page() { return <main><defer name="detail"/><defer name="detail"/></main> }"#, "must occur once"),
        (r#"export const stream = { detail: () => ({}) }; export default function Page(props) { return <main>{props.data.map((row) => <defer name="detail"><p>{row.title}</p></defer>)}</main> }"#, "outside loops"),
    ] {
        let errors = compile_module("index.tsx", source).expect_err("invalid deferred panel");
        assert!(errors.iter().any(|error| error.code == TreCode::Q0104 && error.what.contains(diagnostic)), "{errors:?}");
    }
}
