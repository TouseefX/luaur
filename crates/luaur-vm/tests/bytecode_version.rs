//! Cross-checks the loader against blobs produced by upstream Luau 0.746.
//!
//! The fixtures under `tests/fixtures/` were emitted by
//! `luau-compile --binary` from luau-0.746, once with the default flags
//! (version 14, `LuauCompileFastpcall` on) and once with
//! `--fflags=LuauCompileFastpcall=false` (version 13).
//!
//! Loading either one exercises the whole v12+ framing path: the per-proto
//! byte-length prefix, the `cost` field on inlinable protos, and the per-slot
//! feedback-vector kind byte.

use std::ffi::CString;

use luaur_vm::functions::lua_close::lua_close;
use luaur_vm::functions::lua_l_newstate::lua_l_newstate;
use luaur_vm::functions::luau_load::luau_load;

fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/{}", env!("CARGO_MANIFEST_DIR"), name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("cannot read fixture {path}: {e}"))
}

/// `luau_load` must accept the blob and return 0 (success).
fn assert_loads(name: &str) {
    let blob = fixture(name);
    // Sanity: the fixture really is the version we think it is.
    assert!(!blob.is_empty(), "{name} is empty");

    unsafe {
        let l = lua_l_newstate();
        assert!(!l.is_null(), "luaL_newstate failed");

        let chunk = CString::new(name).unwrap();
        let rc = luau_load(
            l,
            chunk.as_ptr(),
            blob.as_ptr() as *const core::ffi::c_char,
            blob.len(),
            0,
        );

        assert_eq!(rc, 0, "luau_load rejected {name} (version {})", blob[0]);

        lua_close(l);
    }
}

#[test]
fn loads_upstream_version_13() {
    assert_loads("c1_pcall.v13.bc");
}

#[test]
fn loads_upstream_version_14() {
    assert_loads("c1_pcall.v14.bc");
}

#[test]
fn loads_upstream_version_13_with_nested_protos() {
    assert_loads("c3_mix.v13.bc");
}

#[test]
fn loads_upstream_version_14_with_nested_protos() {
    assert_loads("c3_mix.v14.bc");
}

/// This fixture contains actual Luau 0.746 FASTPCALL instructions (not a
/// rewritten version). Its assertions cover normal returns, errors, xpcall,
/// and a protected call that yields and resumes. Both safe-env settings must
/// take the regular-call fallback, matching Luau with LuauFastpcall=false.
#[test]
fn executes_version_14_fastpcall_fallback() {
    use luaur_common::enums::luau_opcode::LuauOpcode;
    use luaur_vm::functions::lua_l_openlibs::lua_l_openlibs;
    use luaur_vm::functions::lua_pcall::lua_pcall;
    use luaur_vm::functions::lua_setsafeenv::lua_setsafeenv;
    use luaur_vm::functions::lua_tolstring::lua_tolstring;

    assert_eq!(LuauOpcode::LOP_FASTPCALL as u8, 89);
    assert_eq!(
        luaur_common::functions::get_op_length::get_op_length(LuauOpcode::LOP_FASTPCALL),
        1
    );
    for (fixture_name, expected) in [
        ("fastpcall_semantics.v14.bc", "fastpcall-ok"),
        ("fastpcall_edges.v14.bc", "edges-ok"),
    ] {
        let blob = fixture(fixture_name);
        assert_eq!(blob[0], 14);
        for safe in [0, 1] {
            unsafe {
                let l = lua_l_newstate();
                assert!(!l.is_null());
                lua_l_openlibs(l);
                // LUA_GLOBALSINDEX in Luau, declared by the VM itself.
                lua_setsafeenv(
                    l,
                    luaur_vm::macros::lua_globalsindex::LUA_GLOBALSINDEX,
                    safe,
                );
                let rc = luau_load(
                    l,
                    c"=fastpcall_semantics".as_ptr(),
                    blob.as_ptr().cast(),
                    blob.len(),
                    0,
                );
                assert_eq!(rc, 0, "load failed in safeenv={safe}");
                let rc = lua_pcall(l, 0, 1, 0);
                let mut len = 0;
                let result = lua_tolstring(l, -1, &mut len);
                let text = if result.is_null() {
                    "<non-string>".to_owned()
                } else {
                    String::from_utf8_lossy(std::slice::from_raw_parts(result.cast(), len))
                        .into_owned()
                };
                assert_eq!(
                    rc, 0,
                    "{fixture_name}: execution failed in safeenv={safe}: {text}"
                );
                assert_eq!(text, expected);
                lua_close(l);
            }
        }
    }
}

/// Manual microbenchmark: `cargo test --release -p luaur-vm --test
/// bytecode_version bench_fastpcall_fallback -- --ignored --nocapture`.
/// Compare the same source with Luau 0.746's CLI at -O2 and with its
/// LuauCompileFastpcall and LuauFastpcall flags enabled/disabled.
#[test]
#[ignore = "manual performance measurement, not a correctness test"]
fn bench_fastpcall_fallback() {
    use luaur_vm::functions::lua_l_openlibs::lua_l_openlibs;
    use luaur_vm::functions::lua_pcall::lua_pcall;
    use luaur_vm::functions::lua_setsafeenv::lua_setsafeenv;
    let blob = fixture("fastpcall_bench.v14.bc");
    assert_eq!(blob[0], 14);
    unsafe {
        let l = lua_l_newstate();
        assert!(!l.is_null());
        lua_l_openlibs(l);
        lua_setsafeenv(l, luaur_vm::macros::lua_globalsindex::LUA_GLOBALSINDEX, 1);
        assert_eq!(
            luau_load(
                l,
                c"=fastpcall_bench".as_ptr(),
                blob.as_ptr().cast(),
                blob.len(),
                0
            ),
            0
        );
        assert_eq!(lua_pcall(l, 0, 1, 0), 0);
        lua_close(l);
    }
}

#[test]
#[ignore = "manual synthetic benchmark"]
fn bench_prune_reused_pcall() {
    use luaur_vm::functions::lua_l_openlibs::lua_l_openlibs;
    use luaur_vm::functions::lua_pcall::lua_pcall;
    use luaur_vm::functions::lua_setsafeenv::lua_setsafeenv;
    let blob = fixture("prune_pcall.v14.bc");
    assert_eq!(blob[0], 14);
    unsafe {
        let l = lua_l_newstate();
        assert!(!l.is_null());
        lua_l_openlibs(l);
        lua_setsafeenv(l, luaur_vm::macros::lua_globalsindex::LUA_GLOBALSINDEX, 1);
        assert_eq!(
            luau_load(
                l,
                c"=prune_pcall".as_ptr(),
                blob.as_ptr().cast(),
                blob.len(),
                0
            ),
            0
        );
        assert_eq!(lua_pcall(l, 0, 1, 0), 0);
        lua_close(l);
    }
}

#[test]
fn uncaught_exception_has_throw_site_without_using_vm_pointer() {
    let payload = std::panic::catch_unwind(|| unsafe {
        luaur_vm::functions::lua_d_throw_ldo::luaD_throw(std::ptr::null_mut(), 4)
    })
    .unwrap_err();
    let exception = payload
        .downcast_ref::<luaur_vm::records::lua_exception::lua_exception>()
        .unwrap();
    assert_eq!(exception.getStatus(), 4);
    assert!(exception.origin().file().ends_with("bytecode_version.rs"));
}
