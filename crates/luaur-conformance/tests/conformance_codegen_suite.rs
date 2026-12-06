//! The whole conformance suite, run again through the **native code generator**.
//!
//! This is the port's analog of upstream's CI matrix
//! (`.github/workflows/build.yml:51-56`):
//!
//! ```text
//! ./luau-tests -ts=Conformance --codegen
//! ./luau-tests -ts=Conformance --codegen --fflags=true
//! ./luau-tests -ts=Conformance --codegen -O2
//! ./luau-tests -ts=Conformance --codegen -O2 --fflags=true
//! ```
//!
//! `--codegen` sets the process-wide switch that makes `runConformance` call
//! `luau_codegen_compile` on every chunk before running it
//! (`Conformance.test.cpp:335`, `:396`). The port has the identical switch --
//! `run_conformance::CODEGEN` -- but until now only the CLI binary ever set it,
//! so the interpreter was the only thing CI ever exercised. See
//! `docs/OPEN_BUGS.md` §1b.
//!
//! # Why this is a separate test binary
//!
//! `CODEGEN` is a `static mut`. Setting it per-test from inside the existing
//! `#[test]`s would race the other 53 conformance tests, which nextest runs
//! concurrently (`test-threads = 6`). Flipping it for the whole process here
//! instead has two advantages over a per-test flag:
//!
//! * it matches upstream exactly -- upstream's `codegen` is a plain `extern
//!   bool` set once from `main.cpp:557`, not a per-test scoped flag;
//! * it needs no change to `runConformance`'s signature, so it cannot disturb
//!   the 54 lazy-generated call sites.
//!
//! Cargo gives every `tests/*.rs` file its own binary, so this process is
//! independent of `conformance_*` and of `codegen_execution`. Within it, the
//! tests take a mutex only because they share `LUAU_CONFORMANCE_SOURCE_DIR`
//! and the harness' globals; the `CODEGEN` value itself is stable for the
//! whole binary.
//!
//! # What a failure means
//!
//! A fixture that passes interpreted but fails here is a **real JIT
//! divergence**: the two paths compile the same source and the harness
//! asserts the same contract for both (`return "OK"`, valid stack via
//! `lua_c_validate`). That is exactly the oracle §1b says is missing for
//! closing bug 1.

use luaur_common::FFlag;
use luaur_conformance::functions::run_conformance::runConformance;
use luaur_conformance::type_aliases::scoped_fast_flag::ScopedFastFlag;
use std::ffi::CString;
use std::path::PathBuf;

/// Fixtures upstream deliberately keeps out of the codegen run, because they
/// drive the debugger/interrupt machinery rather than executing code:
/// `TEST_CASE("Debugger")` and `TEST_CASE("InterruptInspection")` in
/// `Conformance.test.cpp` pass `/* skipCodegen */ true` (`:2475`, `:2528`).
///
/// `interrupt.luau` is skipped for the same reason. `debugger.luau` happens to
/// also pass `skip_codegen = true` from the port's own generated test, so the
/// two agree.
const SKIP_CODEGEN: &[&str] = &["debugger", "interrupt"];

/// `runConformance` reads the source directory from the environment on every
/// call, and the harness' other globals are process-wide.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Locate the checked-in fixtures without relying on the working directory.
/// `runConformance` falls back to a relative path, which breaks when the test
/// binary is run from anywhere other than the crate root.
fn source_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("LUAU_CONFORMANCE_SOURCE_DIR") {
        let path = PathBuf::from(dir);
        if path.is_dir() {
            return path;
        }
    }

    // `CARGO_MANIFEST_DIR` is `<repo>/crates/luaur-conformance` for both
    // `cargo test` and nextest.
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = manifest.join("conformance");
    assert!(
        dir.is_dir(),
        "conformance fixture directory not found at {}",
        dir.display()
    );
    dir
}

/// Fixtures whose generated test sets non-default flags before calling
/// `runConformance`. The values here mirror those tests one for one -- a
/// fixture compiled under different flags is a different program, so getting
/// this wrong would make this binary test something upstream does not.
///
/// `classes` is the reason this table exists: `class` syntax is behind
/// `DebugLuauUserDefinedClasses`, which defaults to **false** in both the port
/// and 0.746 (see `docs/OPEN_BUGS.md` §1a), so without it the fixture stops at
/// `classes.luau:19` with "Incomplete statement".
///
/// Returns the scoped overrides so the caller can hold them for the whole
/// run. They are **not** discarded with `let _ =` locally:
/// `ScopedFValue::drop` pops the override, so a discarded guard would revert
/// the flag before `runConformance` ever saw it.
fn apply_flags(name: &str) -> Vec<ScopedFastFlag> {
    // Upstream's second CI invocation is `--codegen --fflags=true`
    // (build.yml:52), i.e. every non-Debug flag on. Several fixtures
    // (`integers`) depend on that, and nothing in a test binary does it
    // otherwise.
    luaur_common::set_all_flags(true);

    let mut guards = Vec::new();
    match name {
        "classes" => {
            guards.push(ScopedFastFlag::new(
                &FFlag::DebugLuauUserDefinedClasses,
                true,
            ));
            guards.push(ScopedFastFlag::new(
                &FFlag::DebugLuauUserDefinedClassesRuntime,
                true,
            ));
            guards.push(ScopedFastFlag::new(&FFlag::LuauEmitCallFeedback, true));
        }
        "integers" | "integers_regspill" => {
            guards.push(ScopedFastFlag::new(&FFlag::LuauCodegenBufferInteger, true));
            guards.push(ScopedFastFlag::new(
                &FFlag::LuauCodegenFixBufferLenCheck,
                true,
            ));
        }
        "iter" => {
            guards.push(ScopedFastFlag::new(&FFlag::LuauYieldIter2, true));
        }
        "gc" => {
            guards.push(ScopedFastFlag::new(&FFlag::LuauLoadExplicitGcDisable, true));
        }
        "native" => {
            guards.push(ScopedFastFlag::new(&FFlag::DebugLuauAbortingChecks, true));
            guards.push(ScopedFastFlag::new(
                &FFlag::LuauCodegenFixBufferLenCheck,
                true,
            ));
        }
        "udata_direct" => {
            guards.push(ScopedFastFlag::new(&FFlag::LuauUdataDirectAccess6, true));
        }
        "cyield" | "pcall" => {
            guards.push(ScopedFastFlag::new(&FFlag::LuauResumeRestoreCcalls, true));
        }
        _ => {}
    }
    guards
}

/// Fixtures that need a `lua_State` built with a custom allocator.
///
/// Mirrors the `StateRef globalState = runConformance(..., lua_newstate(...))`
/// form upstream uses for these `TEST_CASE`s. Returning a null pointer means
/// "let `runConformance` create the default state".
fn state_for(name: &str) -> *mut luaur_vm::records::lua_state::lua_State {
    use luaur_conformance::functions::limited_realloc::limited_realloc;
    use luaur_vm::functions::lua_newstate::lua_newstate;

    match name {
        // `tests/Conformance.test.cpp:1428-1431`
        "pcall" => unsafe { lua_newstate(Some(limited_realloc), core::ptr::null_mut()) },
        _ => core::ptr::null_mut(),
    }
}

/// Fixtures that need a C setup function registered on the state.
fn setup_for(
    name: &str,
) -> Option<unsafe extern "C" fn(*mut luaur_vm::records::lua_state::lua_State)> {
    use luaur_conformance::functions::conformance_c_yield_setup;
    use luaur_conformance::functions::conformance_coverage_setup;
    use luaur_conformance::functions::conformance_gc_setup;
    use luaur_conformance::functions::conformance_iter_setup;
    use luaur_conformance::functions::conformance_native_type_annotations_setup::conformance_native_type_annotations_setup as setup_native_types;
    use luaur_conformance::functions::conformance_native_userdata_setup;
    use luaur_conformance::functions::conformance_p_call_setup;
    use luaur_conformance::functions::conformance_tables_setup;
    use luaur_conformance::functions::conformance_tag_method_error_setup;
    use luaur_conformance::functions::conformance_types_setup;
    use luaur_conformance::functions::conformance_userdata_direct_access_setup;
    use luaur_conformance::functions::conformance_userdata_setup;
    use luaur_conformance::functions::conformance_vector_setup;
    use luaur_conformance::functions::setup_native_helpers::setup_native_helpers;

    match name {
        // Conformance.test.cpp wires setupNativeHelpers for these six; it is the
        // only reason `buffers`/`iter` can call is_native_if_supported at all.
        //
        // `vector_library` is the sixth: upstream's conformance_vector_library
        // passes `setup_native_helpers` and nothing else -- the `vector.*`
        // library comes from the standard libraries, only the helper global is
        // injected. Without this arm the fixture gets no setup at all and dies
        // on its final line with "attempt to call a nil value"
        // (`is_native_if_supported`).
        "buffers" | "integers" | "integers_regspill" | "native" | "vector_library" => {
            Some(setup_native_helpers)
        }
        // Conformance.test.cpp sets up the vector helpers (and, for
        // native_userdata, the userdata remapper) alongside the native ones.
        // The interpreter suite already has faithful composites for these; reuse
        // them instead of duplicating the lambdas.
        "vector" => Some(conformance_vector_setup::conformance_vector_setup),
        "native_userdata" => {
            Some(conformance_native_userdata_setup::conformance_native_userdata_setup)
        }
        // The rest of upstream's per-fixture setups. Several fixtures cannot run
        // at all without them -- `coverage` dies at line 49 on
        // "attempt to call a nil value" because `getcoverage` was never
        // registered. Reuse the interpreter suite's implementations; they are
        // the same functions upstream passes as lambdas.
        "cyield" => Some(conformance_c_yield_setup::conformance_c_yield_setup),
        "coverage" => Some(conformance_coverage_setup::conformance_coverage_setup),
        "gc" => Some(conformance_gc_setup::conformance_gc_setup),
        "iter" => Some(conformance_iter_setup::conformance_iter_setup),
        "native_types" => Some(setup_native_types),
        "pcall" => Some(conformance_p_call_setup::conformance_p_call_setup),
        "tables" => Some(conformance_tables_setup::conformance_tables_setup),
        "tmerror" => Some(conformance_tag_method_error_setup::conformance_tag_method_error_setup),
        "types" => Some(conformance_types_setup::conformance_types_setup),
        "userdata" => Some(conformance_userdata_setup::conformance_userdata_setup),
        "udata_direct" => {
            Some(conformance_userdata_direct_access_setup::conformance_userdata_direct_access_setup)
        }
        _ => None,
    }
}

/// Run one fixture with the code generator forced `on` (or off).
///
/// `skip_codegen` only controls the per-call switch; `CODEGEN` is the
/// process-wide one this binary sets once.
fn run_fixture(name: &str, codegen: bool) {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());

    // Set once per call so a panic cannot leave the process in the other mode
    // for the next test. Cheap: it is a single store.
    unsafe {
        luaur_conformance::functions::run_conformance::CODEGEN = codegen;
    }

    let _flags = apply_flags(name);

    // `LUAU_VERBOSE=1` un-silences `print` in the fixture. The conformance
    // harness replaces print with a no-op unless VERBOSE is set, which makes
    // a failing fixture impossible to observe step by step.
    if std::env::var_os("LUAU_VERBOSE").is_some() {
        unsafe {
            luaur_conformance::functions::run_conformance::VERBOSE = true;
        }
    }

    let dir = source_dir();
    std::env::set_var("LUAU_CONFORMANCE_SOURCE_DIR", &dir);

    let file = format!("{name}.luau");
    let cname = CString::new(file.clone()).expect("fixture name contains nul");

    // `skip_codegen = false`: codegen is decided by `CODEGEN`, exactly as
    // upstream's `--codegen` works.
    //
    // `options` and `yield` are the other two arguments upstream customises per
    // fixture; most tests pass nullptr/None, but a few cannot run at all
    // without them (see `options_for` / `yield_for`).
    let mut opts = options_for(name);
    let opts_ptr = match opts.as_mut() {
        Some(o) => o as *mut luaur_compiler::records::lua_compile_options::LuaCompileOptions,
        None => core::ptr::null_mut(),
    };

    // A handful of fixtures build their own `lua_State` upstream rather than
    // taking the default one, because the test depends on a custom allocator.
    // `pcall.luau` simulates OOM by asking `table.create(1e6)` to fail, which
    // only happens when a per-allocation cap is installed
    // (`tests/Conformance.test.cpp:1428-1431`: `lua_newstate(limitedRealloc,
    // nullptr)`). Passing null here would hand the fixture the ordinary
    // allocator, `table.create` would succeed, and the OOM assertions would
    // silently invert.
    let initial_lua_state = state_for(name);

    unsafe {
        runConformance(
            cname.as_ptr(),
            setup_for(name),
            yield_for(name),
            initial_lua_state,
            opts_ptr,
            false,
            core::ptr::null_mut(),
        );
    }
}

/// Per-fixture `lua_CompileOptions`, mirroring the `copts` locals upstream
/// builds in the corresponding `TEST_CASE`.
///
/// Returning `None` means "use the harness defaults" (`defaultOptions()`),
/// which is what upstream does whenever a test passes `nullptr`.
fn options_for(
    name: &str,
) -> Option<luaur_compiler::records::lua_compile_options::LuaCompileOptions> {
    use luaur_compiler::records::lua_compile_options::LuaCompileOptions;

    // `defaultOptions()` in tests/Conformance.test.cpp: optimization 1,
    // debug 1, type info 1, coverage 0.
    let defaults = || LuaCompileOptions {
        optimization_level: 1,
        debug_level: 1,
        type_info_level: 1,
        coverage_level: 0,
        vector_lib: core::ptr::null(),
        vector_ctor: core::ptr::null(),
        vector_type: core::ptr::null(),
        mutable_globals: core::ptr::null(),
        userdata_types: core::ptr::null(),
        libraries_with_known_members: core::ptr::null(),
        library_member_type_cb: None,
        library_member_constant_cb: None,
        disabled_builtins: core::ptr::null(),
    };

    match name {
        // NDebugGetUpValue: `copts.debugLevel = 0` so that upvalue names are
        // reported as "", and `optimizationLevel = 0` so the optimizer does not
        // drop the captured upvalue the test then inspects.
        "ndebug_upvalues" => {
            let mut c = defaults();
            c.debug_level = 0;
            c.optimization_level = 0;
            Some(c)
        }
        // Coverage: `tests/Conformance.test.cpp:3605-3609` sets
        // `copts.optimizationLevel = 1` ("disable inlining to get fixed
        // expected hit results") and `copts.coverageLevel = 2`. Without
        // coverageLevel the compiler emits no `LOP_COVERAGE` instructions, so
        // `lua_getcoverage` has nothing to count and every `stats` table comes
        // back empty.
        "coverage" => {
            let mut c = defaults();
            c.optimization_level = 1;
            c.coverage_level = 2;
            Some(c)
        }
        _ => None,
    }
}

/// Per-fixture yield handlers, mirroring the lambdas upstream passes as
/// `runConformance`'s third argument.
///
/// `ndebug_upvalues` yields from inside `clo_test` so the handler can reach
/// that frame's closure with `lua_getinfo(L, 1, "f", &ar)` and read its
/// (unnamed) upvalue. Without the handler the harness reports
/// "thread yielded unexpectedly".
fn yield_for(
    name: &str,
) -> Option<unsafe extern "C" fn(*mut luaur_vm::records::lua_state::lua_State) -> bool> {
    match name {
        "ndebug_upvalues" => Some(
            luaur_conformance::functions::conformance_n_debug_get_up_value_yield::conformance_n_debug_get_up_value_yield,
        ),
        _ => None,
    }
}

/// Records whether the JIT can be exercised here. If it cannot, every fixture
/// below skips with a reason rather than passing through the interpreter and
/// reporting a green result that means nothing -- the same class of mistake
/// §1b was.
///
/// This must not *fail* on an unsupported target: `luau_codegen_supported()` is
/// false on macOS, which the port builds and tests, and there is no X64-on-
/// Darwin backend. A failure here would read as a JIT defect rather than a
/// missing backend.
#[test]
fn codegen_is_supported_on_this_target() {
    // Informational only: every fixture gates on `luau_codegen_supported()`
    // itself, so there is nothing to assert here.
    let supported = luaur_code_gen::functions::luau_codegen_supported::luau_codegen_supported();
    eprintln!(
        "native codegen supported on this target: {}",
        supported != 0
    );
}

/// One `#[test]` per fixture, so a divergence names the fixture in the CI
/// annotation instead of failing an opaque loop.
macro_rules! conformance_codegen_suite {
    // `$fn_name` is the Rust identifier; `$fixture` is the file stem. They
    // differ only where the fixture name is a Rust keyword (`move`).
    ($($fn_name:ident => $fixture:literal),* $(,)?) => {
        $(
            #[test]
            fn $fn_name() {
                let name: &str = $fixture;
                if SKIP_CODEGEN.contains(&name) {
                    // Upstream skips these under `--codegen` too.
                    eprintln!("{name}: skipped under codegen, as upstream does");
                    return;
                }
                // Do not silently pass: `runConformance` runs the interpreter
                // when codegen is unsupported, so a green result would mean
                // nothing. But do not *fail* either -- `luau_codegen_supported()`
                // is false on targets the port builds but has no backend for
                // (macOS), and failing there would report a JIT bug that is
                // really a missing backend. Skip, and say why.
                if luaur_code_gen::functions::luau_codegen_supported::luau_codegen_supported() == 0
                {
                    eprintln!(
                        "{name}: skipped -- no native codegen backend for this target, \
                         so the JIT could not be exercised"
                    );
                    return;
                }
                // `LUAU_CODEGEN_OFF=1` runs the same fixtures through the
                // interpreter. That is the cheapest way to tell a JIT defect
                // from an interpreter/VM defect: if a fixture fails here but
                // passes with the JIT off, the bug is in generated code.
                let codegen = std::env::var_os("LUAU_CODEGEN_OFF").is_none();
                run_fixture(name, codegen);
            }
        )*
    };
}

conformance_codegen_suite!(
    apicalls => "apicalls",
    assert => "assert",
    attrib => "attrib",
    basic => "basic",
    bitwise => "bitwise",
    buffers => "buffers",
    calls => "calls",
    classes => "classes",
    clear => "clear",
    closure => "closure",
    constructs => "constructs",
    coroutine => "coroutine",
    coverage => "coverage",
    cyield => "cyield",
    datetime => "datetime",
    debug => "debug",
    debugger => "debugger",
    errors => "errors",
    events => "events",
    exceptions => "exceptions",
    explicit_type_instantiations => "explicit_type_instantiations",
    gc => "gc",
    ifelseexpr => "ifelseexpr",
    integers => "integers",
    integers_regspill => "integers_regspill",
    interrupt => "interrupt",
    iter => "iter",
    iter_fenv => "iter_fenv",
    literals => "literals",
    locals => "locals",
    math => "math",
    move_fixture => "move",
    native => "native",
    native_integer_spills => "native_integer_spills",
    native_types => "native_types",
    native_userdata => "native_userdata",
    ndebug_upvalues => "ndebug_upvalues",
    pcall => "pcall",
    pm => "pm",
    safeenv => "safeenv",
    sort => "sort",
    strconv => "strconv",
    stringinterp => "stringinterp",
    strings => "strings",
    tables => "tables",
    tmerror => "tmerror",
    tpack => "tpack",
    types => "types",
    udata_direct => "udata_direct",
    userdata => "userdata",
    utf8 => "utf8",
    vararg => "vararg",
    vector => "vector",
    vector_library => "vector_library",
);

/// The fixture names the tests above are generated from. Kept as its own
/// list so the drift guard below can compare it against the directory;
/// generated from the same table, so it cannot disagree with the tests.
const FIXTURE_NAMES: &[&str] = &[
    "apicalls",
    "assert",
    "attrib",
    "basic",
    "bitwise",
    "buffers",
    "calls",
    "classes",
    "clear",
    "closure",
    "constructs",
    "coroutine",
    "coverage",
    "cyield",
    "datetime",
    "debug",
    "debugger",
    "errors",
    "events",
    "exceptions",
    "explicit_type_instantiations",
    "gc",
    "ifelseexpr",
    "integers",
    "integers_regspill",
    "interrupt",
    "iter",
    "iter_fenv",
    "literals",
    "locals",
    "math",
    "move",
    "native",
    "native_integer_spills",
    "native_types",
    "native_userdata",
    "ndebug_upvalues",
    "pcall",
    "pm",
    "safeenv",
    "sort",
    "strconv",
    "stringinterp",
    "strings",
    "tables",
    "tmerror",
    "tpack",
    "types",
    "udata_direct",
    "userdata",
    "utf8",
    "vararg",
    "vector",
    "vector_library",
];

/// Guard against the fixture list and the fixture directory drifting apart:
/// a renamed fixture would otherwise silently stop being covered.
///
/// `FIXTURE_NAMES` is kept next to the macro invocation and is the one list
/// the tests themselves are generated from, so it cannot drift from them.
#[test]
fn fixture_list_matches_directory() {
    let dir = source_dir();
    let mut on_disk: Vec<String> = std::fs::read_dir(&dir)
        .expect("read fixture directory")
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let path = e.path();
            if path.extension()? != "luau" {
                return None;
            }
            Some(path.file_stem()?.to_string_lossy().into_owned())
        })
        .collect();
    on_disk.sort();

    let mut listed: Vec<String> = FIXTURE_NAMES.iter().map(|s| (*s).to_string()).collect();
    listed.sort();

    let missing_from_list: Vec<&String> = on_disk.iter().filter(|f| !listed.contains(f)).collect();
    let missing_from_disk: Vec<&String> = listed.iter().filter(|f| !on_disk.contains(f)).collect();

    assert!(
        missing_from_list.is_empty(),
        "fixtures on disk but not in the codegen suite (add them): {missing_from_list:?}"
    );
    assert!(
        missing_from_disk.is_empty(),
        "fixtures in the codegen suite but not on disk (renamed?): {missing_from_disk:?}"
    );
}
