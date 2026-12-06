//! Generated skeleton item.
//! Node: `cxx:Test:Luau.Conformance:tests/Conformance.test.cpp:4135:conformance_classes`
//! Source: `tests/Conformance.test.cpp`

#[cfg(test)]
#[test]
fn conformance_classes() {
    use crate::functions::run_conformance::runConformance;
    use crate::type_aliases::scoped_fast_flag::ScopedFastFlag;
    use luaur_common::FFlag;

    let _debug_luau_user_defined_classes =
        ScopedFastFlag::new(&FFlag::DebugLuauUserDefinedClasses, true);
    let _debug_luau_user_defined_classes_runtime =
        ScopedFastFlag::new(&FFlag::DebugLuauUserDefinedClassesRuntime, true);
    let _luau_emit_call_feedback = ScopedFastFlag::new(&FFlag::LuauEmitCallFeedback, true);
    // `LuauBytecodeCostModel` is not ported: nothing in the port's Bytecode
    // crate reads it, so setting it would test nothing. It is the one flag of
    // upstream's four that this test cannot mirror. See docs/OPEN_BUGS.md §1c.

    runConformance(
        c"classes.luau".as_ptr(),
        None,
        None,
        core::ptr::null_mut(),
        core::ptr::null_mut(),
        false,
        core::ptr::null_mut(),
    );
}
