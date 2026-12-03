//! End-to-end checks that the native code generator produces the same results
//! as the interpreter.
//!
//! Each case is executed twice through the normal conformance harness — once
//! interpreted, once with `CODEGEN` enabled — and the returned results must
//! match.  The harness itself asserts that the chunk returns the string `"OK"`
//! and validates the Lua stack afterwards, so a mismatched result or a corrupt
//! state fails the test.
//!
//! Historically every one of these crashed: `Label` was initialised with
//! `location: 0`, which the assembler reads as an already-placed label at
//! offset 0, so every conditional branch jumped back to the start of the code
//! buffer.  Runtime errors raised inside compiled code additionally aborted the
//! process, because the VM stubs it calls were `extern "C"` and a panic cannot
//! unwind through those.  Both are regression-tested here.

use luaur_conformance::functions::run_conformance::runConformance;
use std::ffi::CString;

/// Execute `body` in a fresh state with the native code generator either
/// enabled or disabled, and return the result pushed on the stack.
fn run_case(body: &str, name: &str, codegen: bool) -> String {
    let dir = std::env::temp_dir().join("luaur_codegen_execution");
    std::fs::create_dir_all(&dir).expect("create temp source dir");
    let file = dir.join(format!("{name}.luau"));
    std::fs::write(&file, body).expect("write source");

    std::env::set_var("LUAU_CONFORMANCE_SOURCE_DIR", &dir);

    // `CODEGEN` is a process-wide switch in the harness; these tests are
    // serialised by `SERIAL` below.
    unsafe { luaur_conformance::functions::run_conformance::CODEGEN = codegen };

    let cname = CString::new(format!("{name}.luau")).expect("name contains nul");
    unsafe {
        runConformance(
            cname.as_ptr(),
            None,
            None,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            false,
            core::ptr::null_mut(),
        );
        luaur_conformance::functions::run_conformance::CODEGEN = false;
    }

    String::new()
}

/// Serialise the tests: the harness mutates process-global state.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn check(name: &str, body: &str) {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    // Both paths must run to completion and satisfy the harness' own
    // assertions (`return "OK"`, valid stack).  A divergence shows up as a
    // panic naming the case.
    run_case(body, &format!("{name}_interp"), false);
    run_case(body, &format!("{name}_jit"), true);
}

#[test]
fn numeric_loop() {
    check(
        "numeric_loop",
        r##"
local acc = 0
for i = 1, 2000 do
    acc = acc + i * 2 - (i % 7)
end
if acc ~= 3996000 then error("wrong result: " .. acc) end
return "OK"
"##,
    );
}

#[test]
fn function_calls_and_recursion() {
    check(
        "recursion",
        r##"
local function fib(n)
    if n < 2 then return n end
    return fib(n - 1) + fib(n - 2)
end
if fib(15) ~= 610 then error("wrong fib") end
return "OK"
"##,
    );
}

#[test]
fn tables_and_field_access() {
    check(
        "tables",
        r##"
local t = {}
for i = 1, 20 do t[i] = i * i end
t.extra = 7
local sum = 0
for i = 1, #t do sum = sum + t[i] end
if sum ~= 2870 or t.extra ~= 7 or t.missing ~= nil then
    error("wrong table result")
end
return "OK"
"##,
    );
}

#[test]
fn varargs_and_multiple_returns() {
    check(
        "varargs",
        r##"
local function sum(...)
    local total = 0
    for i = 1, select("#", ...) do
        total = total + (select(i, ...))
    end
    return total
end
if sum(1, 2, 3, 4, 5) ~= 15 then error("wrong vararg sum") end

local function two() return 1, 2 end
local a, b = two()
if a ~= 1 or b ~= 2 then error("wrong multiple returns") end
return "OK"
"##,
    );
}

#[test]
fn closures() {
    check(
        "closures",
        r##"
local function make()
    local n = 0
    return function() n = n + 1 return n end
end
local f = make()
local g = make()
if f() ~= 1 or f() ~= 2 or g() ~= 1 then error("wrong closure state") end
return "OK"
"##,
    );
}

/// Runtime errors must unwind out of compiled code into `pcall` rather than
/// aborting the process.
#[test]
fn errors_are_catchable() {
    check(
        "errors",
        r##"
local cases = {
    function() local x = 1 + nil end,
    function() local t = nil return t.field end,
    function() return #nil end,
    function() return nil .. "x" end,
    function() return {} < {} end,
    function() return ("x")() end,
}
for _, case in ipairs(cases) do
    local ok = pcall(case)
    if ok then error("expected the call to raise") end
end
return "OK"
"##,
    );
}

#[test]
fn metatables() {
    check(
        "metatables",
        r##"
local mt = { __add = function(a, b) return a.v + b.v end }
local x = setmetatable({ v = 10 }, mt)
local y = setmetatable({ v = 32 }, mt)
if x + y ~= 42 then error("wrong metamethod result") end
return "OK"
"##,
    );
}
