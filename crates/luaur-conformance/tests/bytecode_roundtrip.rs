//! Round-trips luaur's own compiler output back through the loader.
//!
//! The blob has to agree with itself: the version byte, the per-proto length
//! prefix (v12+), and the v3 typeinfo payload all have to describe the same
//! layout. When `BytecodeBuilder::get_version` carried branches that downgraded
//! the *emitted* version below the *type encoding version*, the loader walked
//! the wrong number of bytes past the typeinfo and aborted in
//! `remap_userdata_types` (`LUAU_ASSERT!(offset == size)`).

use std::ffi::CString;

use luaur_ast::records::parse_options::ParseOptions;
use luaur_bytecode::records::bytecode_builder::BytecodeBuilder;
use luaur_common::enums::luau_bytecode_tag::LBC_VERSION_TARGET;
use luaur_compiler::functions::compile_or_throw_compiler_alt_b::compile_or_throw_bytecode_builder_string_compile_options_parse_options;
use luaur_compiler::records::compile_options::CompileOptions;
use luaur_vm::functions::lua_close::lua_close;
use luaur_vm::functions::lua_l_newstate::lua_l_newstate;
use luaur_vm::functions::luau_load::luau_load;
use luaur_common::records::f_value::FValue;
use luaur_common::FFlag;

/// Restores a FastFlag on drop so a panic cannot leak state into other tests.
struct Restore {
    flag: &'static FValue<bool>,
    old: bool,
}

impl Restore {
    fn set(flag: &'static FValue<bool>, value: bool) -> Self {
        let old = flag.get();
        flag.set(value);
        Self { flag, old }
    }
}

impl Drop for Restore {
    fn drop(&mut self) {
        self.flag.set(self.old);
    }
}

/// Flags whose presence must never change the emitted bytecode *version*.
/// They are process-global, so tests that flip them take this lock.
fn flag_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn compile(source: &str, optimization_level: i32, type_info_level: i32) -> Vec<u8> {
    let mut bcb = BytecodeBuilder::new(None);
    let opts = CompileOptions {
        optimization_level,
        type_info_level,
        ..CompileOptions::default()
    };

    compile_or_throw_bytecode_builder_string_compile_options_parse_options(
        &mut bcb,
        &source.to_string(),
        &opts,
        &ParseOptions::default(),
    );

    bcb.get_bytecode().as_bytes().to_vec()
}

fn assert_loads(blob: &[u8], what: &str) {
    unsafe {
        let l = lua_l_newstate();
        assert!(!l.is_null(), "luaL_newstate failed");

        let chunk = CString::new("=roundtrip").unwrap();
        let rc = luau_load(
            l,
            chunk.as_ptr(),
            blob.as_ptr() as *const core::ffi::c_char,
            blob.len(),
            0,
        );

        assert_eq!(
            rc, 0,
            "luau_load rejected {what} (version byte {})",
            blob[0]
        );

        lua_close(l);
    }
}

/// A function with a nested proto, a feedback vector, and typeinfo.
const SOURCE: &str = r#"
local function f(h) return h(1) + 1 end
print(f(tostring))
local function g(x) return x * 2 end
print(g(21))
"#;

#[test]
fn compiler_emits_target_version() {
    let blob = compile(SOURCE, 1, 1);

    assert_eq!(
        blob[0], LBC_VERSION_TARGET.0 as u8,
        "compiler emitted version {}, expected {}. Emitting a version below the \
         type encoding version produces a self-inconsistent blob.",
        blob[0], LBC_VERSION_TARGET.0
    );
}

#[test]
fn compiler_output_loads_with_type_info() {
    let blob = compile(SOURCE, 2, 1);

    assert_eq!(blob[0], LBC_VERSION_TARGET.0 as u8);
    assert_loads(&blob, "self-emitted bytecode (-O2, typeinfo 1)");
}

#[test]
fn compiler_output_loads_without_type_info() {
    let blob = compile(SOURCE, 1, 0);

    assert_eq!(blob[0], LBC_VERSION_TARGET.0 as u8);
    assert_loads(&blob, "self-emitted bytecode (-O1, typeinfo 0)");
}

#[test]
fn compiler_output_loads_with_typed_userdata() {
    // Userdata types force the typeinfo block to carry tagged bytes, which is
    // what `remap_userdata_types` walks.
    let source = r#"
local function take(v: vec2): vec2
    return v
end
return take
"#;

    let mut bcb = BytecodeBuilder::new(None);
    let userdata_types = [c"vec2".as_ptr(), core::ptr::null()];
    let opts = CompileOptions {
        optimization_level: 1,
        type_info_level: 1,
        vector_type: c"vector".as_ptr(),
        userdata_types: userdata_types.as_ptr(),
        ..CompileOptions::default()
    };

    compile_or_throw_bytecode_builder_string_compile_options_parse_options(
        &mut bcb,
        &source.to_string(),
        &opts,
        &ParseOptions::default(),
    );

    let bytecode = bcb.get_bytecode();
    let blob = bytecode.as_bytes();

    assert_eq!(blob[0], LBC_VERSION_TARGET.0 as u8);
    assert_loads(blob, "self-emitted bytecode with typed userdata");
}

/// Regression guard for the exact failure this file was written for.
///
/// Upstream `getVersion` ignores every `LuauCompile*` flag except
/// `LuauCompileFastpcall`/`DebugLuauUserDefinedClasses`. The port used to return
/// 11 when `LuauEmitCallFeedback` was on, while `getTypeEncodingVersion` kept
/// returning 3, so the blob claimed to be version 11 but carried a v3 typeinfo
/// payload. The loader then desynced inside `remap_userdata_types`.
#[test]
fn unrelated_flags_never_downgrade_the_emitted_version() {
    let _guard = flag_lock();
    let _call_feedback = Restore::set(&FFlag::LuauEmitCallFeedback, true);
    let _udata_direct = Restore::set(&FFlag::LuauCompileUdataDirect, true);
    let _integer2 = Restore::set(&FFlag::LuauIntegerType2, true);
    let _duptable = Restore::set(&FFlag::LuauCompileDuptableConstantPack2, true);

    let blob = compile(SOURCE, 2, 1);

    assert_eq!(
        blob[0], LBC_VERSION_TARGET.0 as u8,
        "a compile-only feature flag downgraded the emitted version to {}",
        blob[0]
    );
    assert_loads(&blob, "bytecode emitted with compile-only flags enabled");
}
