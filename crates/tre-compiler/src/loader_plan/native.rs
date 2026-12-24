use super::*;
use oxc_ast::ast::{LogicalOperator, StaticMemberExpression};

/// A narrow plan whose ASCII request values and renderer props have Rust
/// equivalents. Everything else still uses the verified JS continuation.
#[derive(Debug)]
pub struct NativeRead {
    pub input: NativeInput,
    pub sql: String,
    pub output: NativeOutput,
}

#[derive(Debug)]
pub enum NativeInput {
    TrimmedQuery { name: String, limit: usize },
    Slug { name: String, max_tail: usize },
}

#[derive(Debug)]
pub enum NativeOutput {
    One,
    List { field: String, props: Vec<(String, NativeProp)> },
}

#[derive(Debug)]
pub enum NativeProp {
    Input,
    Text(String),
    ByPresence { present: String, empty: String },
}

pub(super) fn compile(
    source: &str,
    context: &str,
    statements: &[Statement<'_>],
    returned: &Expression<'_>,
    projection: &ReadProjection,
) -> Option<NativeRead> {
    let (input_statement, remaining) = statements.split_first()?;
    let (parameter, expression) = binding(input_statement)?;
    let (input, read_statement) = match (projection, remaining) {
        (ReadProjection::List { .. }, [read]) => {
            (query_input(expression, context)?, read)
        }
        (ReadProjection::One, [guard, read, ..]) => {
            let name = request_field(expression, context, "params")?;
            let max_tail = slug_guard(source, guard, parameter)?;
            (NativeInput::Slug { name: name.into(), max_tail }, read)
        }
        _ => return None,
    };
    let (result, read) = binding(read_statement)?;
    let Expression::AwaitExpression(awaited) = unparen(read) else { return None };
    let Expression::CallExpression(call) = unparen(&awaited.argument) else { return None };
    let [sql, parameters] = call.arguments.as_slice() else { return None };
    let sql = literal(sql.as_expression()?)?;
    let Expression::ArrayExpression(array) = unparen(parameters.as_expression()?) else { return None };
    let [argument] = array.elements.as_slice() else { return None };
    if !identifier(argument.as_expression()?, parameter) {
        return None;
    }
    let output = match projection {
        ReadProjection::One => NativeOutput::One,
        ReadProjection::List { field } => NativeOutput::List {
            field: field.clone(), props: list_props(returned, field, parameter, result)?,
        },
    };
    Some(NativeRead { input, sql, output })
}

fn binding<'a, 'b>(statement: &'a Statement<'b>) -> Option<(&'a str, &'a Expression<'b>)> {
    let Statement::VariableDeclaration(declaration) = statement else { return None };
    let [item] = declaration.declarations.as_slice() else { return None };
    let BindingPattern::BindingIdentifier(name) = &item.id else { return None };
    Some((name.name.as_str(), item.init.as_ref()?))
}

fn member<'a, 'b>(expr: &'a Expression<'b>) -> Option<&'a StaticMemberExpression<'b>> {
    match unparen(expr) {
        Expression::StaticMemberExpression(member) if !member.optional => Some(member),
        _ => None,
    }
}

fn call_member<'a, 'b>(
    expr: &'a Expression<'b>,
    method: &str,
) -> Option<(&'a Expression<'b>, &'a [Argument<'b>])> {
    let Expression::CallExpression(call) = unparen(expr) else { return None };
    let target = member(&call.callee)?;
    if call.optional || target.property.name.as_str() != method {
        return None;
    }
    Some((&target.object, &call.arguments))
}

fn literal(expr: &Expression<'_>) -> Option<String> {
    let text = match unparen(expr) {
        Expression::StringLiteral(s) => s.value.as_str()?,
        Expression::TemplateLiteral(t) if t.expressions.is_empty() => {
            t.quasis.first()?.value.cooked.as_ref()?.as_str()?
        }
        _ => return None,
    };
    text.is_ascii().then(|| text.to_owned())
}

fn request_field<'a>(expression: &'a Expression<'_>, context: &str, group: &str) -> Option<&'a str> {
    let Expression::LogicalExpression(coalesce) = unparen(expression) else { return None };
    if coalesce.operator != LogicalOperator::Coalesce || literal(&coalesce.right)? != "" {
        return None;
    }
    let field = member(&coalesce.left)?;
    let outer = member(&field.object)?;
    let name = field.property.name.as_str();
    if outer.property.name.as_str() != group || !identifier(&outer.object, context)
        || !safe_property(name) || matches!(name,
            "toString" | "toLocaleString" | "valueOf" | "hasOwnProperty" | "isPrototypeOf"
            | "propertyIsEnumerable" | "__defineGetter__" | "__defineSetter__"
            | "__lookupGetter__" | "__lookupSetter__")
    {
        return None;
    }
    Some(name)
}

fn query_input(expression: &Expression<'_>, context: &str) -> Option<NativeInput> {
    let (trim, [start, end]) = call_member(expression, "slice")? else { return None };
    let (input, []) = call_member(trim, "trim")? else { return None };
    let Expression::NumericLiteral(start) = unparen(start.as_expression()?) else { return None };
    let Expression::NumericLiteral(end) = unparen(end.as_expression()?) else { return None };
    if start.value != 0.0 || !(0.0..=4096.0).contains(&end.value) || end.value.fract() != 0.0 {
        return None;
    }
    let name = request_field(input, context, "query")?;
    Some(NativeInput::TrimmedQuery { name: name.into(), limit: end.value as usize })
}

fn slug_guard(source: &str, guard: &Statement<'_>, parameter: &str) -> Option<usize> {
    let Statement::IfStatement(guard) = guard else { return None };
    let Expression::UnaryExpression(negated) = unparen(&guard.test) else { return None };
    if negated.operator != UnaryOperator::LogicalNot {
        return None;
    }
    let (expression, [argument]) = call_member(&negated.argument, "test")? else { return None };
    if !identifier(argument.as_expression()?, parameter) {
        return None;
    }
    let Expression::RegExpLiteral(regex) = unparen(expression) else { return None };
    source.get(regex.span.start as usize..regex.span.end as usize)?
        .strip_prefix("/^[a-z][a-z0-9-]{1,")?.strip_suffix("}$/")?.parse().ok()
}

fn list_props(
    returned: &Expression<'_>,
    rows_field: &str,
    parameter: &str,
    result: &str,
) -> Option<Vec<(String, NativeProp)>> {
    let Expression::ObjectExpression(object) = unparen(returned) else { return None };
    let mut props = Vec::new();
    for item in &object.properties {
        let ObjectPropertyKind::ObjectProperty(prop) = item else { return None };
        let field = prop.key.static_name()?.as_str()?.to_owned();
        if field == rows_field {
            continue;
        }
        let value = if identifier(&prop.value, parameter) {
            NativeProp::Input
        } else if let Expression::ConditionalExpression(branch) = unparen(&prop.value) {
            let test = member(&branch.test)?;
            if test.property.name.as_str() != "length" || !identifier(&test.object, result) {
                return None;
            }
            NativeProp::ByPresence { present: literal(&branch.consequent)?, empty: literal(&branch.alternate)? }
        } else {
            NativeProp::Text(literal(&prop.value)?)
        };
        props.push((field, value));
    }
    Some(props)
}
