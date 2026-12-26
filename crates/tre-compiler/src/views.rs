use std::collections::BTreeMap;

use oxc_allocator::Allocator;
use oxc_ast::ast::{
    BindingPattern, Declaration, ImportDeclarationSpecifier, Program, PropertyKey, Statement, TSSignature, TSType,
};
use oxc_parser::Parser;
use oxc_semantic::SemanticBuilder;
use oxc_span::{GetSpan, SourceType, Span};
use tre_core::{TreCode, TreError};

use crate::aot::{LocalBody, LocalComponent};

pub(crate) const BUNDLED_UI_MODULE: &str = "/@tre/ui/ui.view.tsx";

pub(crate) type ViewImports = BTreeMap<String, ViewReference>;
type LoadView<'a> = dyn Fn(&str, &str) -> Result<(String, String), String> + 'a;

pub(crate) struct ViewReference {
    pub module: String,
    pub export: String,
}

pub(crate) struct ViewModule<'a> {
    pub source: &'a str,
    pub components: BTreeMap<String, LocalComponent<'a>>,
    pub imports: ViewImports,
    pub props: BTreeMap<String, BTreeMap<String, ViewProp>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PropKind { String, Number, Boolean }

pub(crate) struct ViewProp {
    pub optional: bool,
    pub kind: Option<PropKind>,
}

fn view_props(ty: &TSType<'_>) -> Option<BTreeMap<String, ViewProp>> {
    let TSType::TSTypeLiteral(object) = ty else { return None };
    object.members.iter().map(|member| {
        let TSSignature::TSPropertySignature(property) = member else { return None };
        if property.computed { return None; }
        let name = match &property.key {
            PropertyKey::StaticIdentifier(identifier) => identifier.name.as_str().to_owned(),
            PropertyKey::StringLiteral(literal) => literal.value.as_str()?.to_owned(),
            _ => return None,
        };
        let kind = property.type_annotation.as_ref().and_then(|annotation| match &annotation.type_annotation {
            TSType::TSStringKeyword(_) => Some(PropKind::String),
            TSType::TSNumberKeyword(_) => Some(PropKind::Number),
            TSType::TSBooleanKeyword(_) => Some(PropKind::Boolean),
            _ => None,
        });
        Some((name, ViewProp { optional: property.optional, kind }))
    }).collect()
}

#[derive(Default)]
pub(crate) struct ViewGraph<'a> {
    pub imports: ViewImports,
    pub modules: BTreeMap<String, ViewModule<'a>>,
    pub styles: Vec<(String, String)>,
}

pub(crate) fn is_view_path(path: &str) -> bool {
    path.ends_with(".view.tsx") || matches!(path, crate::TRE_UI | crate::TRE_HEADLESS | crate::TRE_LIVE | crate::TRE_ICONS)
}

pub(crate) fn diagnostic(path: &str, source: &str, span: Span, message: impl Into<String>) -> TreError {
    let (line, column) = crate::offset_to_line_col(source, span.start);
    TreError::from_code(TreCode::Q0104, message)
        .with_location(format!("{path}:{line}:{column}"))
}

pub(crate) fn link<'a>(
    allocator: &'a Allocator,
    program: &Program<'_>,
    path: &str,
    source: &str,
    load: &LoadView<'_>,
) -> Result<ViewGraph<'a>, TreError> {
    let mut linker = Linker { allocator, load, graph: ViewGraph::default(), stack: Vec::new() };
    let imports = linker.imports(program, path, source, false)?;
    linker.graph.imports = imports;
    Ok(linker.graph)
}

struct Linker<'a, 'load> {
    allocator: &'a Allocator,
    load: &'load LoadView<'load>,
    graph: ViewGraph<'a>,
    stack: Vec<String>,
}

impl<'a> Linker<'a, '_> {
    fn imports(
        &mut self,
        program: &Program<'_>,
        path: &str,
        source: &str,
        in_view: bool,
    ) -> Result<ViewImports, TreError> {
        let mut imports = ViewImports::new();
        for statement in &program.body {
            let Statement::ImportDeclaration(decl) = statement else { continue };
            if decl.import_kind.is_type() {
                continue;
            }
            let Some(specifier) = decl.source.value.as_str() else { continue };
            if !is_view_path(specifier) {
                if in_view && !specifier.ends_with(".css") {
                    return Err(diagnostic(path, source, decl.span,
                        "view modules may import only other views, local CSS and types"));
                }
                continue;
            }
            let error = |message| diagnostic(path, source, decl.span, message);
            if !(specifier.starts_with("./") || specifier.starts_with("../") || matches!(specifier, crate::TRE_UI | crate::TRE_UI_VIEW | crate::TRE_HEADLESS | crate::TRE_LIVE | crate::TRE_ICONS)) {
                return Err(error("view imports must be relative paths or a bundled Tre package".to_owned()));
            }
            let Some(bindings) = &decl.specifiers else {
                return Err(error("view imports must use named bindings".to_owned()));
            };
            let (target, contents) = (self.load)(path, specifier).map_err(|message| error(message))?;
            if self.stack.contains(&target) {
                return Err(error(format!("circular view import of `{target}`")));
            }
            if !self.graph.modules.contains_key(&target) {
                if self.stack.len() >= 32 {
                    return Err(error("view import depth exceeds 32".to_owned()));
                }
                self.stack.push(target.clone());
                self.load_module(&target, &contents)?;
                self.stack.pop();
            }
            for binding in bindings {
                let ImportDeclarationSpecifier::ImportSpecifier(named) = binding else {
                    return Err(error("view imports must use named bindings".to_owned()));
                };
                if named.import_kind.is_type() {
                    continue;
                }
                let local = named.local.name.as_str();
                let Some(exported_name) = named.imported.identifier_name() else {
                    return Err(error("view exports must be imported by identifier".to_owned()));
                };
                let export = exported_name.as_str();
                if !local.as_bytes().first().is_some_and(u8::is_ascii_uppercase) {
                    return Err(error(format!("view binding `{local}` must start with an uppercase letter")));
                }
                if !self.graph.modules[&target].components.contains_key(export) {
                    return Err(error(format!("view `{target}` does not export component `{export}`")));
                }
                if imports.insert(local.to_owned(), ViewReference {
                    module: target.clone(), export: export.to_owned(),
                }).is_some() {
                    return Err(error(format!("duplicate view binding `{local}`")));
                }
            }
        }
        Ok(imports)
    }

    fn load_module(&mut self, path: &str, contents: &str) -> Result<(), TreError> {
        let allocator = self.allocator;
        let source = allocator.alloc_str(contents);
        let parsed = Parser::new(allocator, source, SourceType::tsx()).parse();
        if parsed.fatal_error || !parsed.diagnostics.is_empty() {
            return Err(parsed.diagnostics.first()
                .map(|diagnostic| crate::parser_diagnostic(path, source, &diagnostic.message, &diagnostic.labels))
                .unwrap_or_else(|| TreError::from_code(TreCode::Q0104, "fatal view parse error").with_location(path)));
        }
        let program = allocator.alloc(parsed.program);
        let mut components = BTreeMap::new();
        let mut props = BTreeMap::new();
        for statement in &program.body {
            let unsupported = || diagnostic(path, source, statement.span(),
                "a view module may contain imports, types and exported view functions");
            let function = match statement {
                Statement::ImportDeclaration(_)
                | Statement::TSInterfaceDeclaration(_)
                | Statement::TSTypeAliasDeclaration(_) => continue,
                Statement::ExportDeclaration(export) => match &export.declaration {
                    Declaration::FunctionDeclaration(function) => function,
                    Declaration::TSInterfaceDeclaration(_) | Declaration::TSTypeAliasDeclaration(_) => continue,
                    _ => return Err(unsupported()),
                },
                _ => return Err(unsupported()),
            };
            let Some(id) = &function.id else { continue };
            let name = id.name.as_str();
            let error = || diagnostic(path, source, function.span,
                format!("view `{name}` must be a synchronous function with at most one named props parameter and one return expression"));
            if function.r#async || function.generator || function.params.rest.is_some()
                || function.params.items.len() > 1
                || function.params.items.first().is_some_and(|param| {
                    !matches!(&param.pattern, BindingPattern::BindingIdentifier(_))
                        || param.initializer.is_some()
                })
            {
                return Err(error());
            }
            let Some(body) = &function.body else { return Err(error()) };
            let [Statement::ReturnStatement(ret)] = &body.statements[..] else { return Err(error()) };
            let Some(expr) = &ret.argument else { return Err(error()) };
            if components.insert(name.to_owned(), LocalComponent {
                props_param: crate::first_param_name(&function.params),
                body: LocalBody::Expr(expr),
            }).is_some() {
                return Err(diagnostic(path, source, function.span, format!("duplicate view export `{name}`")));
            }
            if let Some(contract) = function.params.items.first()
                .and_then(|param| param.type_annotation.as_ref())
                .and_then(|annotation| view_props(&annotation.type_annotation))
            {
                props.insert(name.to_owned(), contract);
            }
        }
        let imports = self.imports(program, path, source, true)?;
        if !imports.is_empty() {
            let semantic = SemanticBuilder::new_compiler().with_build_nodes(true).build(program);
            crate::validate_view_bindings(&semantic.semantic, &imports, path, source)?;
        }
        self.graph.styles.extend(crate::collect_css_imports(program, path, source)?
            .into_iter().map(|css| (path.to_owned(), css)));
        self.graph.modules.insert(path.to_owned(), ViewModule { source, components, imports, props });
        Ok(())
    }
}
