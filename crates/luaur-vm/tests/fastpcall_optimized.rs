//! Opt-in differential checks using upstream-produced version 14 bytecode.
//! Run the fixture in a yieldable thread so the fast path can actually run.

use luaur_vm::functions::{
    lua_close::lua_close, lua_l_newstate::lua_l_newstate, lua_l_openlibs::lua_l_openlibs,
    lua_resume::lua_resume, lua_setsafeenv::lua_setsafeenv, lua_tolstring::lua_tolstring,
    luau_load::luau_load,
};

#[test]
fn optimized_fastpcall_matches_fallback_in_yieldable_threads() {
    let fixtures: &[(&[u8], &str)] = &[
        (
            include_bytes!("fixtures/fastpcall_semantics.v14.bc"),
            "fastpcall-ok",
        ),
        (
            include_bytes!("fixtures/fastpcall_edges.v14.bc"),
            "edges-ok",
        ),
    ];
    for enabled in [false, true] {
        luaur_common::FFlag::LuauFastpcall.set(enabled);
        for safe in [0, 1] {
            for usage in [false, true] {
                luaur_common::FFlag::LuauClosureUsageCounter.set(usage);
                for &(blob, expected) in fixtures {
                    #[cfg(debug_assertions)]
                    let before = luaur_vm::functions::luau_execute::FASTPCALL_HITS
                        .load(core::sync::atomic::Ordering::Relaxed);
                    unsafe {
                        let l = lua_l_newstate();
                        assert!(!l.is_null());
                        lua_l_openlibs(l);
                        lua_setsafeenv(
                            l,
                            luaur_vm::macros::lua_globalsindex::LUA_GLOBALSINDEX,
                            safe,
                        );
                        assert_eq!(
                            luau_load(
                                l,
                                c"=fastpcall".as_ptr(),
                                blob.as_ptr().cast(),
                                blob.len(),
                                0
                            ),
                            0
                        );
                        let status = lua_resume(l, core::ptr::null_mut(), 0);
                        let mut len = 0;
                        let ptr = lua_tolstring(l, -1, &mut len);
                        let result = if ptr.is_null() {
                            "<non-string>".to_owned()
                        } else {
                            String::from_utf8_lossy(std::slice::from_raw_parts(ptr.cast(), len))
                                .into_owned()
                        };
                        assert_eq!(status, 0, "enabled={enabled} safe={safe}: {result}");
                        assert_eq!(result, expected);
                        lua_close(l);
                    }
                    #[cfg(debug_assertions)]
                    {
                        let after = luaur_vm::functions::luau_execute::FASTPCALL_HITS
                            .load(core::sync::atomic::Ordering::Relaxed);
                        if enabled && safe == 1 {
                            assert!(after > before, "expected a fast handler frame");
                        }
                        if !enabled {
                            assert_eq!(after, before, "disabled path must not use fast frames");
                        }
                    }
                }
            }
        }
    }
    luaur_common::FFlag::LuauClosureUsageCounter.set(false);
    luaur_common::FFlag::LuauFastpcall.set(false);
}

/// Compare both paths on the same VM and fixture; not an Android FPS test.
#[test]
#[ignore = "manual synthetic benchmark"]
fn benchmark_fastpcall_against_fallback() {
    let blob = include_bytes!("fixtures/fastpcall_bench.v14.bc");
    for enabled in [false, true] {
        luaur_common::FFlag::LuauFastpcall.set(enabled);
        for sample in 0..5 {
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
                let start = std::time::Instant::now();
                let status = lua_resume(l, core::ptr::null_mut(), 0);
                let elapsed = start.elapsed();
                assert_eq!(status, 0);
                println!("fastpcall={enabled} sample={sample} elapsed={elapsed:?}");
                lua_close(l);
            }
        }
    }
    luaur_common::FFlag::LuauFastpcall.set(false);
}
