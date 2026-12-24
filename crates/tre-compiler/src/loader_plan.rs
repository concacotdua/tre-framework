//! A conservative continuation lowering for sequential PostgreSQL read loaders.
//!
//! The original function remains the compatibility path. This pass replaces
//! only verified, directly awaited host operations with generator yields.
//! A verified subset of single reads can also run natively for ASCII input.
//! The continuation keeps JavaScript semantics outside that subset.

use std::collections::BTreeSet;

use oxc_allocator::Allocator;
use oxc_ast::ast::{
    Argument, BindingPattern, CallExpression, Expression, ObjectPropertyKind, PropertyKind,
    Statement, UnaryOperator, VariableDeclarationKind,
};
use oxc_parser::Parser;
use oxc_span::SourceType;

mod native;
pub use native::{NativeInput, NativeOutput, NativeProp, NativeRead};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadProjection {
    /// A returned object contains the result array at one static field; all
    /// other expressions can observe only its length.
    List { field: String },
    /// The handler returns the first result row, optionally with a null guard.
    One,
}

pub struct ReadLoaderPlan {
    pub javascript: String,
    pub projection: Option<ReadProjection>,
    pub native: Option<NativeRead>,
}

/// Lower an already-transpiled loader function. Return None on any syntax or
/// effect outside the supported subset; callers must retain the original JS.
pub fn compile_read_loader(source: &str) -> Option<ReadLoaderPlan> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::mjs()).parse();
    if parsed.fatal_error || !parsed.diagnostics.is_empty() || parsed.program.body.len() != 1 {
        return None;
    }
    let Statement::ExpressionStatement(statement) = &parsed.program.body[0] else {
        return None;
    };
    let Expression::FunctionExpression(function) = unparen(&statement.expression) else {
        return None;
    };
    if !function.r#async || function.generator || function.params.rest.is_some() {
        return None;
    }
    let [param] = function.params.items.as_slice() else { return None };
    let BindingPattern::BindingIdentifier(context) = &param.pattern else { return None };
    if param.initializer.is_some() || reserved(context.name.as_str()) {
        return None;
    }
    let context = context.name.as_str();
    let body = function.body.as_ref()?;
    if !body.directives.is_empty() {
        return None;
    }
    let mut locals = BTreeSet::new();
    let mut awaits = Vec::new();
    let mut reads = Vec::new();
    let (last, preceding) = body.statements.split_last()?;
    for (index, statement) in preceding.iter().enumerate() {
        match statement {
            Statement::VariableDeclaration(declaration) if declaration.kind == VariableDeclarationKind::Const => {
                for item in &declaration.declarations {
                    let BindingPattern::BindingIdentifier(binding) = &item.id else { return None };
                    let name = binding.name.as_str();
                    if name == context || reserved(name) || locals.contains(name) {
                        return None;
                    }
                    let expression = item.init.as_ref()?;
                    if let Expression::AwaitExpression(awaited) = unparen(expression) {
                        let first_only = host_read(&awaited.argument, context, &locals)?;
                        awaits.push(awaited.span.start as usize);
                        reads.push((name, first_only, index, declaration.declarations.len() == 1));
                    } else if !pure(expression, context, &locals) {
                        return None;
                    }
                    locals.insert(name);
                }
            }
            Statement::IfStatement(guard) if guard.alternate.is_none() => {
                if !pure(&guard.test, context, &locals) || !throw_guard(&guard.consequent, context, &locals) {
                    return None;
                }
            }
            _ => return None,
        }
    }
    let Statement::ReturnStatement(returned) = last else { return None };
    let returned = returned.argument.as_ref()?;
    if awaits.is_empty() || !pure(returned, context, &locals) {
        return None;
    }
    let projection = if let [(name, first_only, index, true)] = reads.as_slice() {
        project_rows(returned, &preceding[index + 1..], name, *first_only)
    } else {
        None
    };
    let native = projection.as_ref().and_then(|projection| {
        native::compile(source, context, preceding, returned, projection)
    });
    let start = body.span.start as usize;
    let mut code = source.get(start..body.span.end as usize)?.to_owned();
    for position in awaits.into_iter().rev() {
        let offset = position.checked_sub(start)?;
        if code.get(offset..offset + 5)? != "await" {
            return None;
        }
        code.replace_range(offset..offset + 5, "yield");
    }
    Some(ReadLoaderPlan { javascript: format!("(function*({context}){code})"), projection, native })
}

fn reserved(name: &str) -> bool {
    matches!(name, "Object" | "Error" | "String" | "JSON" | "Promise" | "Number" | "arguments" | "yield")
}

fn unparen<'a, 'b>(expression: &'a Expression<'b>) -> &'a Expression<'b> {
    match expression {
        Expression::ParenthesizedExpression(inner) => unparen(&inner.expression),
        _ => expression,
    }
}

fn identifier(expression: &Expression<'_>, name: &str) -> bool {
    matches!(unparen(expression), Expression::Identifier(id) if id.name.as_str() == name)
}

fn safe_property(name: &str) -> bool {
    !matches!(name, "__proto__" | "prototype" | "constructor" | "then")
}

fn args_pure(args: &[Argument<'_>], context: &str, locals: &BTreeSet<&str>) -> bool {
    args.iter().all(|arg| arg.as_expression().is_some_and(|expr| pure(expr, context, locals)))
}

fn host_read(expression: &Expression<'_>, context: &str, locals: &BTreeSet<&str>) -> Option<bool> {
    let Expression::CallExpression(call) = unparen(expression) else { return None };
    let Expression::StaticMemberExpression(method) = unparen(&call.callee) else { return None };
    let Expression::StaticMemberExpression(pg) = unparen(&method.object) else { return None };
    let supported = !call.optional && !method.optional && !pg.optional &&
        matches!(method.property.name.as_str(), "query" | "queryOne") &&
        pg.property.name.as_str() == "pg" && identifier(&pg.object, context) &&
        (1..=2).contains(&call.arguments.len()) && args_pure(&call.arguments, context, locals);
    supported.then(|| method.property.name.as_str() == "queryOne")
}

// The projection is an additional optimization after continuation validation.
// It observes a result's presence or row count, never the values of its cells.
// Any other usage keeps the normal JSON continuation.
fn project_rows(returned: &Expression<'_>, following: &[Statement<'_>], result: &str, first_only: bool) -> Option<ReadProjection> {
    if first_only {
        if !identifier(returned, result) || !following.iter().all(|statement| {
            matches!(statement, Statement::IfStatement(guard) if
                matches!(unparen(&guard.test), Expression::UnaryExpression(test) if
                    test.operator == UnaryOperator::LogicalNot && identifier(&test.argument, result)))
        }) {
            return None;
        }
        return Some(ReadProjection::One);
    }
    if !following.is_empty() {
        return None;
    }
    let Expression::ObjectExpression(object) = unparen(returned) else { return None };
    let mut names = BTreeSet::new();
    let mut field = None;
    for item in &object.properties {
        let ObjectPropertyKind::ObjectProperty(property) = item else { return None };
        let name = property.key.static_name()?;
        let key = name.as_str()?;
        if key.contains('.') || !names.insert(key.to_owned()) {
            return None;
        }
        if identifier(&property.value, result) {
            if field.replace(key.to_owned()).is_some() {
                return None;
            }
        } else if !projection_scalar(&property.value, result) {
            return None;
        }
    }
    field.map(|field| ReadProjection::List { field })
}

fn projection_scalar(expression: &Expression<'_>, result: &str) -> bool {
    match unparen(expression) {
        Expression::Identifier(id) => id.name.as_str() != result,
        Expression::StringLiteral(_) | Expression::NumericLiteral(_) |
        Expression::BooleanLiteral(_) | Expression::NullLiteral(_) => true,
        Expression::TemplateLiteral(template) => template.expressions.is_empty(),
        Expression::ConditionalExpression(value) => {
            matches!(unparen(&value.test), Expression::StaticMemberExpression(member)
                if identifier(&member.object, result) && member.property.name.as_str() == "length") &&
                projection_scalar(&value.consequent, result) && projection_scalar(&value.alternate, result)
        }
        _ => false,
    }
}

fn pure(expression: &Expression<'_>, context: &str, locals: &BTreeSet<&str>) -> bool {
    match unparen(expression) {
        Expression::Identifier(id) => locals.contains(id.name.as_str()),
        Expression::StringLiteral(_) | Expression::NumericLiteral(_) |
        Expression::BooleanLiteral(_) | Expression::NullLiteral(_) => true,
        Expression::TemplateLiteral(template) => template.expressions.iter().all(|expr| pure(expr, context, locals)),
        Expression::StaticMemberExpression(member) => {
            if member.optional || !safe_property(member.property.name.as_str()) {
                return false;
            }
            if identifier(&member.object, context) {
                matches!(member.property.name.as_str(), "params" | "query" | "route" | "path")
            } else {
                pure(&member.object, context, locals)
            }
        }
        Expression::ArrayExpression(array) => array.elements.iter().all(|item|
            item.as_expression().is_some_and(|expr| pure(expr, context, locals))),
        Expression::ObjectExpression(object) => object.properties.iter().all(|item| {
            let ObjectPropertyKind::ObjectProperty(property) = item else { return false };
            !property.computed && !property.method && property.kind == PropertyKind::Init &&
                property.key.static_name().is_some_and(|name| name.as_str().is_some_and(safe_property)) &&
                pure(&property.value, context, locals)
        }),
        Expression::LogicalExpression(value) =>
            pure(&value.left, context, locals) && pure(&value.right, context, locals),
        Expression::ConditionalExpression(value) =>
            pure(&value.test, context, locals) && pure(&value.consequent, context, locals) &&
            pure(&value.alternate, context, locals),
        Expression::UnaryExpression(value) if value.operator == UnaryOperator::LogicalNot =>
            pure(&value.argument, context, locals),
        Expression::CallExpression(call) => pure_call(call, context, locals),
        _ => false,
    }
}

fn pure_call(call: &CallExpression<'_>, context: &str, locals: &BTreeSet<&str>) -> bool {
    let Expression::StaticMemberExpression(member) = unparen(&call.callee) else { return false };
    if call.optional || member.optional || !args_pure(&call.arguments, context, locals) {
        return false;
    }
    match member.property.name.as_str() {
        "trim" => call.arguments.is_empty() && pure(&member.object, context, locals),
        "slice" => call.arguments.len() <= 2 && pure(&member.object, context, locals),
        "test" => call.arguments.len() == 1 && matches!(unparen(&member.object), Expression::RegExpLiteral(_)),
        _ => false,
    }
}

fn throw_guard(statement: &Statement<'_>, context: &str, locals: &BTreeSet<&str>) -> bool {
    let statement = if let Statement::BlockStatement(block) = statement {
        let [only] = block.body.as_slice() else { return false };
        only
    } else {
        statement
    };
    let Statement::ThrowStatement(thrown) = statement else { return false };
    let Expression::CallExpression(call) = unparen(&thrown.argument) else { return false };
    let Expression::StaticMemberExpression(member) = unparen(&call.callee) else { return false };
    if call.optional || member.optional || member.property.name.as_str() != "assign" ||
        !identifier(&member.object, "Object") {
        return false;
    }
    let [error, fields] = call.arguments.as_slice() else { return false };
    let Some(Expression::NewExpression(error)) = error.as_expression().map(unparen) else { return false };
    if !identifier(&error.callee, "Error") || error.arguments.len() > 1 ||
        !args_pure(&error.arguments, context, locals) {
        return false;
    }
    let Some(Expression::ObjectExpression(fields)) = fields.as_expression().map(unparen) else { return false };
    let [ObjectPropertyKind::ObjectProperty(status)] = fields.properties.as_slice() else { return false };
    !status.computed && !status.method && status.kind == PropertyKind::Init &&
        status.key.is_specific_static_name("status") &&
        matches!(unparen(&status.value), Expression::NumericLiteral(_))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowers_sequential_reads_and_pure_guards() {
        let source = "(async function get(ctx){const q=(ctx.query.q??``).trim().slice(0,64);if(!/^[a-z]*$/.test(q))throw Object.assign(new Error(`Invalid`),{status:404});const rows=await ctx.pg.query(`SELECT value FROM items`,[q]);return{q,rows,msg:rows.length?``:`No results`}})";
        let plan = compile_read_loader(source).unwrap();
        assert!(plan.javascript.starts_with("(function*(ctx)"));
        assert!(plan.javascript.contains("yield ctx.pg.query"));
        assert!(!plan.javascript.contains("await ctx.pg"));
        assert_eq!(plan.projection, Some(ReadProjection::List { field: "rows".into() }));
    }

    #[test]
    fn only_projects_rows_when_the_continuation_cannot_inspect_cells() {
        let direct = "(async function get(ctx){const row=await ctx.pg.queryOne('select 1');if(!row)throw Object.assign(new Error('Missing'),{status:404});return row})";
        assert_eq!(compile_read_loader(direct).unwrap().projection, Some(ReadProjection::One));
        for source in [
            "(async function get(ctx){const rows=await ctx.pg.query('select 1');return {rows,first:rows.length}})",
            "(async function get(ctx){const row=await ctx.pg.queryOne('select 1');return {value:row.value}})",
            "(async function get(ctx){const rows=await ctx.pg.query('select 1');return {rows,copy:rows}})",
            "(async function get(ctx){const rows=await ctx.pg.query('select 1');return {rows,'rows.length':42}})",
            "(async function get(ctx){const rows=await ctx.pg.query('select 1');const copy=rows;return {rows,copy}})",
        ] {
            assert_eq!(compile_read_loader(source).unwrap().projection, None, "{source}");
        }
    }

    #[test]
    fn leaves_dynamic_and_effectful_handlers_on_the_compatibility_path() {
        for source in [
            "(async function get(ctx){const v=await ctx.pg.query('select 1');return await other(v)})",
            "(async function get(ctx){const v=await ctx.pg.execute('delete from items');return v})",
            "(async function get(ctx){const v=await ctx.pg.query('select 1');ctx.live.publish('x',v);return v})",
            "(async function get(ctx){const v=await ctx.pg.query('select 1');return {v,ctx}})",
            "(async function get(ctx){const v=await ctx.pg.query('select 1');return v.constructor})",
            "(async function get(ctx){const v=await ctx.pg.query('select 1');return {get then(){return ()=>v}}})",
            "(async function get(ctx){const v=await ctx.pg.query('select 1');return v.map(x=>x)})",
            "(async function get(ctx){try{const v=await ctx.pg.query('select 1');return v}catch(e){return null}})",
        ] {
            assert!(compile_read_loader(source).is_none(), "{source}");
        }
    }
}
