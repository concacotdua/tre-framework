use std::path::Path;

use oxc_allocator::Allocator;
use oxc_codegen::{Codegen, CodegenOptions, CodegenReturn};
use oxc_parser::Parser;
use oxc_semantic::SemanticBuilder;
use oxc_span::SourceType;
use oxc_transformer::{JsxOptions, JsxRuntime, TransformOptions, Transformer};
use tre_core::{TreCode, TreError};

/// Transpiles a TypeScript / TSX snippet into clean browser-ready ESM JavaScript
/// using `oxc_transformer` + `oxc_codegen` (strips TS types and lowers JSX).
pub fn transpile_ts_to_esm(virtual_path: &str, source: &str) -> Result<String, TreError> {
    transpile(virtual_path, source, CodegenOptions::default(), |output| output.code)
}

/// Emits compact ESM for production assets while keeping public export names.
pub fn transpile_minified_ts_to_esm(virtual_path: &str, source: &str) -> Result<String, TreError> {
    transpile(virtual_path, source, CodegenOptions::minify(), |output| output.code)
}

pub(crate) fn transpile_mapped_qrl(
    virtual_path: &str,
    wrapped: &str,
    body: std::ops::Range<usize>,
    module: &str,
    source: &str,
    offset: usize,
) -> Result<(String, Option<String>), TreError> {
    let options = CodegenOptions {
        source_map_path: Some(virtual_path.into()),
        ..Default::default()
    };
    transpile(virtual_path, wrapped, options, |output| {
        let map = output.map.map(|map| {
            let start = utf16_position(&wrapped[..body.start]);
            let end = utf16_position(&wrapped[..body.end]);
            let original = utf16_position(&source[..offset]);
            let mut builder = oxc_sourcemap::SourceMapBuilder::default();
            let source_id = builder.add_source_and_content(module, source);
            for token in map.get_tokens() {
                let position = (token.get_src_line(), token.get_src_col());
                let (line, column, source_id) = if token.get_source_id().is_some()
                    && (start..end).contains(&position)
                {
                    let line = position.0 - start.0;
                    let column = if line == 0 {
                        original.1 + position.1 - start.1
                    } else {
                        position.1
                    };
                    (original.0 + line, column, Some(source_id))
                } else {
                    (0, 0, None)
                };
                builder.add_token(token.get_dst_line(), token.get_dst_col(), line, column, source_id, None);
            }
            builder.into_sourcemap().to_json_string()
        });
        (output.code, map)
    })
}

fn utf16_position(prefix: &str) -> (u32, u32) {
    let mut line = 0;
    let mut column = 0;
    let mut previous_cr = false;
    for ch in prefix.chars() {
        match ch {
            '\n' if previous_cr => {}
            '\n' | '\r' | '\u{2028}' | '\u{2029}' => {
                line += 1;
                column = 0;
            }
            _ => column += ch.len_utf16() as u32,
        }
        previous_cr = ch == '\r';
    }
    (line, column)
}

fn transpile<T>(
    virtual_path: &str,
    source: &str,
    codegen: CodegenOptions,
    result: impl FnOnce(CodegenReturn<'_>) -> T,
) -> Result<T, TreError> {
    let allocator = Allocator::default();
    let path = Path::new(virtual_path);
    let source_type = SourceType::from_path(path).unwrap_or_else(|_| SourceType::tsx());

    let parsed = Parser::new(&allocator, source, source_type).parse();
    if parsed.fatal_error || !parsed.diagnostics.is_empty() {
        let msg = parsed
            .diagnostics
            .into_iter()
            .map(|d| d.message.to_string())
            .collect::<Vec<_>>()
            .join("; ");
        return Err(TreError::from_code(
            TreCode::Q0104,
            format!("transpile parse failure: {msg}"),
        ));
    }

    let mut program = parsed.program;
    let sem = SemanticBuilder::new()
        .with_excess_capacity(2.0)
        .build(&program);
    let scoping = sem.semantic.into_scoping();

    let mut opts = TransformOptions {
        jsx: JsxOptions {
            jsx_plugin: true,
            runtime: JsxRuntime::Classic,
            pragma: Some("__tre_h".to_string()),
            pragma_frag: Some("__tre_frag".to_string()),
            ..JsxOptions::default()
        },
        ..TransformOptions::default()
    };
    // Ensure TypeScript stripping is active for `.ts` / `.tsx`.
    opts.typescript.only_remove_type_imports = false;

    let ret = Transformer::new(&allocator, path, &opts).build_with_scoping(scoping, &mut program);
    if !ret.diagnostics.is_empty() {
        let msg = ret
            .diagnostics
            .into_iter()
            .map(|d| d.message.to_string())
            .collect::<Vec<_>>()
            .join("; ");
        return Err(TreError::from_code(
            TreCode::Q0104,
            format!("Oxc transformer failure: {msg}"),
        ));
    }

    Ok(result(Codegen::new().with_options(codegen).build(&program)))
}
