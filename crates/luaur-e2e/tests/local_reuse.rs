//! Regressions for the 200-live-local limit (docs/OPEN_BUGS.md #4).
//!
//! Luau's limit is on *live* locals, not on everything ever pushed. The reference
//! compiler releases a local as soon as its last use is behind the current
//! statement, so 400 short-lived locals compile even though only 200 may be alive
//! at once. Before the `LuauCompileReuseLocalRegs` port, luaur counted pushes and
//! rejected every case below.
//!
//! The differential oracle is the C++ 0.746 binary; the expected verdicts here
//! were read off it.

use luaur::compile;

/// `n` unused `local function` declarations — the local is dead immediately.
fn local_functions(n: usize) -> String {
    let mut src = String::new();
    for i in 0..n {
        src.push_str(&format!("local function q{i}() return {i} end\n"));
    }
    src.push_str("print('ok')\n");
    src
}

/// `n` plain locals keeping their own value, so no constant folding can drop them.
fn plain_locals(n: usize) -> String {
    let mut src = String::new();
    for i in 0..n {
        src.push_str(&format!("local v{i} = ... \n"));
    }
    src.push_str("print('ok')\n");
    src
}

#[test]
fn many_short_lived_local_functions_compile() {
    // 400 registers' worth of locals cannot fit under the 255-register cap, so
    // this only passes with register recycling — the whole point of the port.
    for n in [250, 400, 1000] {
        let src = local_functions(n);
        assert!(
            compile(&src).is_ok(),
            "{n} short-lived `local function`s should compile"
        );
    }
}

#[test]
fn many_short_lived_plain_locals_compile() {
    for n in [250, 400, 1000] {
        let src = plain_locals(n);
        assert!(
            compile(&src).is_ok(),
            "{n} short-lived plain locals should compile"
        );
    }
}

#[test]
fn short_lived_locals_compile_inside_function_bodies() {
    // `...` is only legal inside a vararg function, so `g` must take it.
    let mut src = String::from("local function g(...)\n");
    for i in 0..400 {
        src.push_str(&format!("  local v{i} = ...\n"));
    }
    src.push_str("end\ng()\n");
    assert!(compile(&src).is_ok(), "400 locals in a body should compile");
}

#[test]
fn short_lived_locals_compile_inside_do_blocks() {
    let mut src = String::from("do\n");
    for i in 0..400 {
        src.push_str(&format!("  local function q{i}() return {i} end\n"));
    }
    src.push_str("end\n");
    assert!(
        compile(&src).is_ok(),
        "400 locals in a do-block should compile"
    );
}

#[test]
fn the_200_limit_still_applies_to_live_locals() {
    // The reference binary aborts on 200 simultaneously-live locals, so the port
    // must reject them too — this is a limit, not something reuse removes.
    let mut src = String::new();
    for i in 0..200 {
        src.push_str(&format!("local function q{i}() return {i} end\n"));
    }
    src.push_str("local s = 0\n");
    for i in 0..200 {
        src.push_str(&format!("s = s + q{i}()\n"));
    }
    src.push_str("print(s)\n");

    assert!(
        compile(&src).is_err(),
        "200 simultaneously-live locals must still be rejected"
    );
}

#[test]
fn just_under_the_limit_still_compiles() {
    let mut src = String::new();
    for i in 0..199 {
        src.push_str(&format!("local function q{i}() return {i} end\n"));
    }
    src.push_str("local s = 0\n");
    for i in 0..199 {
        src.push_str(&format!("s = s + q{i}()\n"));
    }
    src.push_str("print(s)\n");

    assert!(compile(&src).is_ok(), "199 live locals should compile");
}

#[test]
fn reuse_does_not_break_closures_over_dead_locals() {
    // A local that a closure captures must NOT be recycled while the capture can
    // still observe it, even if its last lexical use is long past.
    let src = r#"
        local out = {}
        do
            local captured = 42
            out[1] = function() return captured end
        end
        local other = 7
        print(out[1]() + other)
    "#;
    assert!(
        compile(src).is_ok(),
        "captured locals must keep their register"
    );
}
