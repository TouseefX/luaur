//! Port of upstream `tests/Compiler.test.cpp::NoLimitOnReusedLocals`.
//!
//! The 200-local limit must count *live* locals, not every local ever pushed.
//! Upstream keeps `activeLocals` and decrements it when a local is released,
//! so a chunk that declares and drops locals in sequence is unbounded. The
//! port gated on `local_stack.len()`, which only shrinks when a scope is
//! popped — so ~200 top-level `local function` declarations (whose name is
//! released at the end of the statement without popping the chunk scope)
//! failed to compile with "compilation failed".

use luaur_ast::records::allocator::Allocator;
use luaur_ast::records::ast_name_table::AstNameTable;
use luaur_ast::records::parse_options::ParseOptions;
use luaur_ast::records::parser::Parser;
use luaur_bytecode::records::bytecode_builder::BytecodeBuilder;
use luaur_compiler::functions::compile_or_throw_compiler::compile_or_throw_bytecode_builder_parse_result_ast_name_table_compile_options;
use luaur_compiler::records::compile_options::CompileOptions;

/// Compile `src` and report whether it produced bytecode. A `CompileError`
/// arrives as a `panic_any` payload, so a rejection shows up as `Err`.
fn compiles(src: &str) -> Result<(), String> {
    let mut allocator = Allocator::allocator();
    let mut names = AstNameTable::new(&mut allocator);
    let result = Parser::parse(src, src.len(), &mut names, &mut allocator, ParseOptions::default());

    assert!(result.errors.is_empty(), "test source does not parse");

    let mut bcb = BytecodeBuilder::new(None);
    let mut opts = CompileOptions::default();

    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        compile_or_throw_bytecode_builder_parse_result_ast_name_table_compile_options(
            &mut bcb, &result, &mut names, &mut opts,
        );
    }))
    .map_err(|payload| {
        payload
            .downcast_ref::<luaur_compiler::records::compile_error::CompileError>()
            .map(|e| e.message().to_string())
            .unwrap_or_else(|| "<non-CompileError panic>".to_string())
    })
}

/// Upstream `NoLimitOnReusedLocals`: 1000 sequential locals, each released
/// before the next is declared.
#[test]
fn no_limit_on_reused_locals() {
    let mut src = String::new();
    for i in 0..1000 {
        src.push_str(&format!("local foo{i} = ... * {i}\n"));
    }
    src.push_str("local bar = ...\n");

    compiles(&src).expect("1000 sequential locals must compile");
}

/// The case a real module hits: many top-level function declarations.
#[test]
fn many_top_level_local_functions() {
    let mut src = String::new();
    for i in 0..400 {
        src.push_str(&format!("local function f{i}(a) return a + {i} end\n"));
    }
    src.push_str("print(f0(1))\n");

    compiles(&src).expect("400 top-level local functions must compile");
}

/// The limit still has to bite when locals are genuinely live.
#[test]
fn limit_still_applies() {
    let mut src = String::from("local function f(a)\n");
    for i in 0..250 {
        src.push_str(&format!("  local v{i} = a + {i}\n"));
    }
    src.push_str("  return v0\nend\n");

    let err = match compiles(&src) {
        Ok(()) => panic!("250 simultaneously-live locals must be rejected"),
        Err(e) => e,
    };
    assert!(
        err.contains("exceeded limit"),
        "expected the local-register limit message, got {err:?}"
    );
}
