//! TEMPORARY diagnostic: run an inline probe script through the conformance harness.
#[cfg(test)]
#[test]
fn zz_tmp_probe() {
    use crate::functions::blockable_realloc::blockable_realloc;
    use crate::functions::run_conformance::runConformance;
    use luaur_vm::functions::lua_newstate::lua_newstate;

    std::env::set_var("PROBE_GC", "1");
    let st = unsafe { lua_newstate(Some(blockable_realloc), core::ptr::null_mut()) };
    runConformance(
        c"zz_probe.luau".as_ptr(),
        None,
        None,
        st,
        core::ptr::null_mut(),
        false,
        core::ptr::null_mut(),
    );
}
