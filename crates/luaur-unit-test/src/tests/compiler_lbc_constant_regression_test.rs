//! Pins the `LuauBytecodeTag` constant tags to Luau 0.746.
//!
//! Source: `Common/include/Luau/Bytecode.h` — the `LuauBytecodeTag` enum, whose
//! members are all implicit (`LBC_CONSTANT_NIL = 0`, then `++`). Getting one of
//! these wrong does not fail loudly: the compiler writes a tag and the loader
//! reads a different constant type, so the breakage shows up far away.
//!
//! 0.746 adds `LBC_CONSTANT_VECTORD` (11), which moved `LBC_CONSTANT__COUNT`
//! from 11 to 12. This test previously asserted 11 and so pinned the *pre-0.746*
//! layout.

#[cfg(test)]
#[test]
fn compiler_lbc_constant_regression_test() {
    use luaur_common::enums::luau_bytecode_tag::LuauBytecodeTag;

    assert_eq!(LuauBytecodeTag::LBC_CONSTANT_NIL.0, 0);
    assert_eq!(LuauBytecodeTag::LBC_CONSTANT_BOOLEAN.0, 1);
    assert_eq!(LuauBytecodeTag::LBC_CONSTANT_NUMBER.0, 2);
    assert_eq!(LuauBytecodeTag::LBC_CONSTANT_STRING.0, 3);
    assert_eq!(LuauBytecodeTag::LBC_CONSTANT_IMPORT.0, 4);
    assert_eq!(LuauBytecodeTag::LBC_CONSTANT_TABLE.0, 5);
    assert_eq!(LuauBytecodeTag::LBC_CONSTANT_CLOSURE.0, 6);
    assert_eq!(LuauBytecodeTag::LBC_CONSTANT_VECTOR.0, 7);
    assert_eq!(LuauBytecodeTag::LBC_CONSTANT_TABLE_WITH_CONSTANTS.0, 8);
    assert_eq!(LuauBytecodeTag::LBC_CONSTANT_INTEGER.0, 9);
    assert_eq!(LuauBytecodeTag::LBC_CONSTANT_CLASS_SHAPE.0, 10);
    assert_eq!(LuauBytecodeTag::LBC_CONSTANT_VECTORD.0, 11);

    // `LBC_CONSTANT__COUNT` must always be the last member: it is the bound the
    // loader uses when validating a tag it just read.
    assert_eq!(LuauBytecodeTag::LBC_CONSTANT__COUNT.0, 12);
}
