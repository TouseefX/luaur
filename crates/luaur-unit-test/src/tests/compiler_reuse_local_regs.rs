//! Regression coverage for the register-reuse half of the local limit.
//!
//! `docs/OPEN_BUGS.md` bug 4: the port rejected any function with 200
//! simultaneously *pushed* locals, where C++ Luau rejects only 200
//! simultaneously *live* ones -- it releases each local once its last use is
//! behind the current statement (`LuauCompileReuseLocalRegs`). A chunk of
//! short-lived locals therefore compiled upstream and failed here.
//!
//! The sibling `compiler_out_of_locals` test covers the opposite direction
//! (200 locals that genuinely stay live must still be rejected). These two
//! together pin both sides of the limit.

#[cfg(test)]
#[test]
fn compiler_dead_locals_do_not_count_against_the_limit() {
    use alloc::string::String;
    use luaur_ast::records::parse_options::ParseOptions;
    use luaur_bytecode::records::bytecode_builder::BytecodeBuilder;
    use luaur_compiler::functions::compile_or_throw_compiler_alt_b::
        compile_or_throw_bytecode_builder_string_compile_options_parse_options;
    use luaur_compiler::records::compile_options::CompileOptions;

    // 400 locals, each read only by its own initializer expression so that it
    // is dead immediately after its statement. `= ...` (not a constant) keeps
    // them from being dropped as redundant by `areLocalsRedundant`, which is
    // what makes this the reproducer from the bug report rather than a
    // constant-folding no-op.
    let mut source = String::new();
    for i in 0..400 {
        let mut temp = String::from("local v");
        temp.push_str(&i.to_string());
        temp.push_str(" = ...\n");
        source.push_str(&temp);
    }

    let mut options = CompileOptions::default();
    options.debug_level = 2;

    let parse_options = ParseOptions::default();

    let mut bcb = BytecodeBuilder::new(None);

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        compile_or_throw_bytecode_builder_string_compile_options_parse_options(
            &mut bcb,
            &source,
            &options,
            &parse_options,
        );
    }));

    if let Err(err) = &result {
        let msg = err
            .downcast_ref::<luaur_compiler::records::compile_error::CompileError>()
            .map(|e| alloc::format!("{e}"))
            .or_else(|| err.downcast_ref::<String>().cloned())
            .unwrap_or_default();
        panic!("400 dead locals must compile like C++ Luau does, but: {msg}");
    }
}
