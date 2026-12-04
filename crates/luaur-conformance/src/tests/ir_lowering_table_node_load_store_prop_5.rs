//! Generated skeleton item.
//! Node: `cxx:Test:Luau.Conformance:tests/IrLowering.test.cpp:2763:ir_lowering_table_node_load_store_prop_5`
//! Source: `tests/IrLowering.test.cpp`
//! Graph edges:
//! - declared_by: source_file tests/IrLowering.test.cpp
//! - source_includes:
//!   - includes -> source_file VM/include/lua.h
//!   - includes -> source_file VM/include/lualib.h
//!   - includes -> source_file Compiler/include/luacode.h
//!   - includes -> source_file Bytecode/include/Luau/BytecodeBuilder.h
//!   - includes -> source_file CodeGen/include/Luau/CodeGen.h
//!   - includes -> source_file Compiler/include/Luau/Compiler.h
//!   - includes -> source_file Ast/include/Luau/Parser.h
//!   - includes -> source_file CodeGen/include/Luau/IrBuilder.h
//!   - includes -> source_file tests/ScopedFlags.h
//!   - includes -> source_file tests/ConformanceIrHooks.h
//! - incoming:
//!   - declares <- source_file tests/IrLowering.test.cpp
//! - outgoing:
//!   - calls -> method LoweringFixture::getCodegenAssembly (tests/IrLowering.test.cpp)
//!   - calls -> method AssemblyBuilderX64::test (CodeGen/src/AssemblyBuilderX64.cpp)
//!   - translates_to -> rust_item ir_lowering_table_node_load_store_prop_5

#[cfg(test)]
#[test]
fn ir_lowering_table_node_load_store_prop_5() {
    use crate::records::lowering_fixture::LoweringFixture;
    use crate::type_aliases::scoped_fast_flag::ScopedFastFlag;
    use luaur_common::FFlag;
    use std::ffi::CString;

    let _linear_setup_entry_state =
        ScopedFastFlag::new(&FFlag::LuauCodegenLinearSetupEntryState3, true);
    let _record_all_block_exit_info =
        ScopedFastFlag::new(&FFlag::LuauCodegenRecordAllBlockExitInfo, true);

    let mut fixture = LoweringFixture::default();
    let source = CString::new(
        r#"
local function test(t: { w: number, h: number, data: {vector} }, uv: vector)
    uv *= vector.create(t.w, t.h)
    uv -= vector.create(.5,.5)
    local uv0 = vector.floor(uv)
    local uv1 = vector.ceil(uv)
    local a = uv - uv0
    local x0 = uv0.x % t.w
    local x1 = uv1.x % t.w
    local y0 = (uv0.y % t.h) * t.w
    local y1 = (uv1.y % t.h) * t.w
    return a, x0, x1, y0, y1
end
"#,
    )
    .unwrap();

    let actual = format!(
        "\n{}",
        fixture.get_codegen_assembly(source.as_ptr(), false, 1, 2, true)
    );
    let expected = r#"; function test($arg0, $arg1) line 2
bb_0:
  CHECK_TAG R0, ttable, exit(entry)
  CHECK_TAG R1, tvector, exit(entry)
  JUMP bb_2
bb_2:
  JUMP bb_bytecode_1
bb_bytecode_1:
  %8 = LOAD_POINTER R0
  %9 = GET_SLOT_NODE_ADDR %8, 0u, K0 ('w')
  CHECK_SLOT_MATCH %9, K0 ('w'), bb_fallback_3
  %11 = LOAD_TVALUE %9, 0i
  STORE_TVALUE R3, %11
  JUMP bb_linear_34
bb_linear_34:
  %258 = GET_SLOT_NODE_ADDR %8, 2u, K1 ('h')
  CHECK_SLOT_MATCH %258, K1 ('h'), bb_fallback_5
  %260 = LOAD_TVALUE %258, 0i
  STORE_TVALUE R4, %260
  CHECK_SAFE_ENV exit(4)
  CHECK_TAG R3, tnumber, exit(6)
  CHECK_TAG R4, tnumber, exit(6)
  %268 = LOAD_DOUBLE R3
  %269 = LOAD_DOUBLE R4
  %270 = NUM_TO_FLOAT %268
  %271 = NUM_TO_FLOAT %269
  STORE_VECTOR R2, %270, %271, 0
  STORE_TAG R2, tvector
  %276 = LOAD_TVALUE R1, 0i, tvector
  %277 = LOAD_TVALUE R2, 0i, tvector
  %278 = MUL_VEC %276, %277
  %281 = LOAD_TVALUE K5 (0.5, 0.5, 0), 0i, tvector
  %283 = SUB_VEC %278, %281
  %286 = FLOOR_VEC %283
  %289 = CEIL_VEC %283
  %292 = SUB_VEC %283, %286
  %293 = TAG_VECTOR %292
  STORE_TVALUE R4, %293
  %295 = EXTRACT_VEC %286, 0i
  %296 = FLOAT_TO_NUM %295
  STORE_TVALUE R7, %11
  %311 = MOD_NUM %296, %268
  STORE_DOUBLE R5, %311
  STORE_TAG R5, tnumber
  %317 = EXTRACT_VEC %289, 0i
  %318 = FLOAT_TO_NUM %317
  STORE_DOUBLE R7, %318
  STORE_TVALUE R8, %11
  %333 = MOD_NUM %318, %268
  STORE_SPLIT_TVALUE R6, tnumber, %333
  %339 = EXTRACT_VEC %286, 1i
  %340 = FLOAT_TO_NUM %339
  STORE_TVALUE R10, %260
  %355 = MOD_NUM %340, %269
  STORE_DOUBLE R8, %355
  STORE_TVALUE R9, %11
  %371 = MUL_NUM %355, %268
  STORE_DOUBLE R7, %371
  %377 = EXTRACT_VEC %289, 1i
  %378 = FLOAT_TO_NUM %377
  STORE_DOUBLE R10, %378
  %393 = MOD_NUM %378, %269
  STORE_DOUBLE R9, %393
  %409 = MUL_NUM %393, %268
  STORE_TVALUE R8, %293
  STORE_SPLIT_TVALUE R9, tnumber, %311
  STORE_SPLIT_TVALUE R10, tnumber, %333
  STORE_SPLIT_TVALUE R11, tnumber, %371
  STORE_SPLIT_TVALUE R12, tnumber, %409
  INTERRUPT 54u
  RETURN R8, 5i
"#;

    assert_eq!(actual, expected);
}
