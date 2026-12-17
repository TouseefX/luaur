//! Targeted integration tests covering:
//! 1. AArch64 host cross-assembly (ABI registers, stack frame, `LOP_FASTPCALL` lowering)
//!    and DWARF2 `.eh_frame` FDE layout/walking (`UnwindBuilderDwarf2`).
//! 2. Bytecode v14 `LOP_FASTPCALL` compiler emission + interpreter/JIT parity across
//!    `pcall` and `xpcall` (nested, erroring, multi-return, yielding, unsafe env).
//! 3. Upstream sync & register-allocator regressions (`table.find` `rawfind`, `table.clear`,
//!    `IrValueLocationTracking` `STORE_TAG` preservation, `IrRegAllocX64` stack-spill reload).
//! 4. Full 134-entry `luauF_table` wiring and `extern "C-unwind"` fastcall execution.

use std::ffi::CString;

use luaur_ast::records::parse_options::ParseOptions;
use luaur_bytecode::records::bytecode_builder::BytecodeBuilder;
use luaur_code_gen::enums::arch::Arch;
use luaur_code_gen::enums::code_gen_flags::CodeGenFlags;
use luaur_code_gen::enums::ir_cmd::IrCmd;
use luaur_code_gen::enums::ir_op_kind::IrOpKind;
use luaur_code_gen::enums::ir_value_kind::IrValueKind;
use luaur_code_gen::enums::target::Target;
use luaur_code_gen::functions::get_assembly::get_assembly;
use luaur_code_gen::records::assembly_builder_x_64::AssemblyBuilderX64;
use luaur_code_gen::records::assembly_options::AssemblyOptions;
use luaur_code_gen::records::compilation_options::CompilationOptions;
use luaur_code_gen::records::ir_function::IrFunction;
use luaur_code_gen::records::ir_inst::IrInst;
use luaur_code_gen::records::ir_op::IrOp;
use luaur_code_gen::records::ir_reg_alloc_x_64::IrRegAllocX64;
use luaur_code_gen::records::lowering_stats::{FunctionStats_Enable, LoweringStats};
use luaur_code_gen::records::register_a_64::RegisterA64;
use luaur_code_gen::records::register_x_64::RegisterX64;
use luaur_code_gen::records::unwind_builder_dwarf_2::UnwindBuilderDwarf2;
use luaur_code_gen::records::value_restore_location::ValueRestoreLocation;
use luaur_common::enums::luau_builtin_function::LuauBuiltinFunction as LBF;
use luaur_common::FFlag;
use luaur_compiler::functions::compile_or_throw_compiler_alt_b::compile_or_throw_bytecode_builder_string_compile_options_parse_options;
use luaur_compiler::records::compile_options::CompileOptions;
use luaur_conformance::functions::run_conformance::runConformance;
use luaur_vm::functions::lua_close::lua_close;
use luaur_vm::functions::lua_l_newstate::lua_l_newstate;
use luaur_vm::functions::luau_f_missing::luau_f_missing;
use luaur_vm::functions::luau_load::luau_load;
use luaur_vm::macros::luau_f_table::luauF_table;

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn run_both_modes(name: &str, body: &str) {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join("luaur_upstream_sync_tests");
    std::fs::create_dir_all(&dir).expect("create temp dir");

    for (suffix, codegen) in [("interp", false), ("jit", true)] {
        let filename = format!("{name}_{suffix}.luau");
        std::fs::write(dir.join(&filename), body).expect("write source");
        std::env::set_var("LUAU_CONFORMANCE_SOURCE_DIR", &dir);

        unsafe { luaur_conformance::functions::run_conformance::CODEGEN = codegen };
        let cname = CString::new(filename).expect("nul in filename");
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
    }
}

#[test]
fn a64_host_cross_assembly_handles_fastpcall_and_buffers() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let source = r##"
local function helper(x: number): number
    if x < 0 then
        error("neg")
    end
    return x * 2
end

local function driver(n: number): number
    local b = buffer.create(16)
    local acc = 0
    for i = 0, n do
        buffer.writeu32(b, 0, i)
        local ok, v = pcall(helper, buffer.readu32(b, 0))
        if ok then
            acc += v
        end
    end
    return acc
end

return driver(4)
"##;

    let mut bcb = BytecodeBuilder::new(None);
    let opts = CompileOptions {
        optimization_level: 2,
        type_info_level: 1,
        ..CompileOptions::default()
    };
    compile_or_throw_bytecode_builder_string_compile_options_parse_options(
        &mut bcb,
        &source.to_string(),
        &opts,
        &ParseOptions::default(),
    );
    let blob = bcb.get_bytecode().as_bytes().to_vec();
    assert_eq!(
        blob[0], 14,
        "expected v14 bytecode with LuauCompileFastpcall"
    );

    unsafe {
        let l = lua_l_newstate();
        assert!(!l.is_null());
        let chunk = CString::new("=a64_test").unwrap();
        assert_eq!(
            luau_load(l, chunk.as_ptr(), blob.as_ptr() as *const _, blob.len(), 0),
            0
        );

        let mut stats = LoweringStats::default();
        stats.function_stats_flags = FunctionStats_Enable;
        let asm_opts = AssemblyOptions {
            target: Target::A64,
            compilation_options: CompilationOptions {
                flags: CodeGenFlags::CodeGen_ColdFunctions as u32,
                ..CompilationOptions::default()
            },
            output_binary: false,
            include_assembly: true,
            include_ir: true,
            include_outlined_code: false,
            include_ir_types: false,
            include_ir_prefix: Default::default(),
            include_use_info: Default::default(),
            include_cfg_info: Default::default(),
            include_reg_flow_info: Default::default(),
            annotator: None,
            annotator_context: core::ptr::null_mut(),
        };

        let asm = get_assembly(l, -1, asm_opts, &mut stats);
        lua_close(l);

        assert!(!asm.is_empty(), "A64 assembly output was empty");
        assert_eq!(stats.reg_alloc_errors, 0, "A64 reg_alloc_errors != 0");
        assert_eq!(stats.lowering_errors, 0, "A64 lowering_errors != 0");
        assert!(
            asm.contains("INVOKE_FASTPCALL"),
            "expected INVOKE_FASTPCALL in A64 IR output"
        );
        // A64 ABI uses x22..x25 for VM state/base/nativeContext/constants.
        assert!(
            asm.contains("x22") && asm.contains("x23"),
            "expected A64 ABI registers x22/x23 in assembly"
        );
    }
}

#[test]
fn dwarf2_a64_unwind_frame_has_valid_cie_and_fde_records() {
    let mut unwind = UnwindBuilderDwarf2::default();
    unwind.start_info(Arch::A64);
    unwind.start_function();
    let saved = [
        RegisterA64::x29,
        RegisterA64::x30,
        RegisterA64::x19,
        RegisterA64::x20,
        RegisterA64::x21,
        RegisterA64::x22,
        RegisterA64::x23,
        RegisterA64::x24,
        RegisterA64::x25,
    ];
    unwind.prologue_a_64(32, 256, &saved);
    unwind.finish_function(0, 128);
    unwind.finish_info();

    let size = unwind.get_unwind_info_size(128);
    assert!(size > 16, "expected non-trivial DWARF2 unwind info");

    let mut buf = vec![0u8; size + 16];
    let fde_finalized = unwind.finalize(
        buf.as_mut_ptr() as *mut core::ffi::c_char,
        0,
        0x1000_0000usize as *mut core::ffi::c_void,
        128,
    );
    assert_eq!(fde_finalized, 1, "expected 1 finalized FDE function");

    // Walk `.eh_frame` records manually the same way `visit_fde_entries` does on Apple/Android.
    let mut off = 0usize;
    let mut cie_count = 0usize;
    let mut fde_count = 0usize;
    while off + 4 <= size {
        let len = u32::from_ne_bytes(buf[off..off + 4].try_into().unwrap()) as usize;
        if len == 0 {
            break;
        }
        assert!(off + 4 + len <= size, "DWARF2 record overran buffer");
        let id = u32::from_ne_bytes(buf[off + 4..off + 8].try_into().unwrap());
        if id == 0 {
            cie_count += 1;
        } else {
            fde_count += 1;
        }
        off += 4 + len;
    }
    assert_eq!(cie_count, 1, "expected exactly 1 CIE record");
    assert_eq!(fde_count, 1, "expected exactly 1 FDE record");
}

#[test]
fn fastpcall_v14_compiler_and_execution_parity() {
    assert!(
        FFlag::LuauCompileFastpcall.get(),
        "LuauCompileFastpcall should default to true"
    );

    let source = r##"
local function fail(msg)
    error(msg, 0)
end

local function multi(a, b, c)
    return a + 1, b + 2, c + 3
end

-- Basic success & multi-return
local ok, a, b, c = pcall(multi, 10, 20, 30)
assert(ok == true and a == 11 and b == 22 and c == 33)

-- Basic error
local ok2, err2 = pcall(fail, "boom")
assert(ok2 == false and err2 == "boom")

-- Nested pcall + xpcall
local ok3, res3 = xpcall(function()
    local iok, ierr = pcall(fail, "inner")
    assert(not iok and ierr == "inner")
    error("outer", 0)
end, function(e)
    return "handled:" .. tostring(e)
end)
assert(ok3 == false and res3 == "handled:outer")

-- Error handler itself throwing
local ok4, res4 = xpcall(function()
    error("first", 0)
end, function()
    error("handler_boom", 0)
end)
assert(ok4 == false and res4 == "error in error handling")

-- Yielding inside pcall/xpcall
local co = coroutine.create(function()
    local okc, v1, v2 = pcall(function(x)
        local y = coroutine.yield(x + 1)
        return y * 2, y * 3
    end, 5)
    assert(okc == true and v1 == 20 and v2 == 30)
    return "co_done"
end)
local r1, y1 = coroutine.resume(co)
assert(r1 and y1 == 6)
local r2, y2 = coroutine.resume(co, 10)
assert(r2 and y2 == "co_done")

-- C function inside pcall
local ok5, n = pcall(math.abs, -42)
assert(ok5 and n == 42)

-- Shadowed pcall in local scope must not use builtin
do
    local pcall = function(fn, x) return "shadow", fn(x) end
    local tag, val = pcall(function(x) return x + 7 end, 3)
    assert(tag == "shadow" and val == 10)
end

return "OK"
"##;

    // Confirm compiler emits FASTPCALL in bytecode dump
    let mut bcb = BytecodeBuilder::new(None);
    bcb.set_dump_flags(BytecodeBuilder::DUMP_CODE);
    let opts = CompileOptions {
        optimization_level: 2,
        ..CompileOptions::default()
    };
    compile_or_throw_bytecode_builder_string_compile_options_parse_options(
        &mut bcb,
        &source.to_string(),
        &opts,
        &ParseOptions::default(),
    );
    assert_eq!(bcb.get_bytecode().as_bytes()[0], 14);
    assert!(
        bcb.dump_everything().contains("FASTPCALL"),
        "expected FASTPCALL opcode in compiled bytecode"
    );

    run_both_modes("fastpcall_parity", source);
}

#[test]
fn x64_regalloc_stack_spill_reload_ignores_converted_location() {
    // Regression test for upstream commit 7a3d37e:
    // restoring an Int value from a stack spill must NOT apply a Double->Int
    // conversion recorded later as a value restore location.
    let mut build = AssemblyBuilderX64::assembly_builder_x_64_bool_i32(true, 0);
    let mut function = IrFunction::default();

    let mut inst0 = IrInst::ir_inst_new(IrCmd::BUFFER_READI32, &[]);
    inst0.last_use = 2;
    function.instructions.push(inst0);

    let mut inst1 = IrInst::ir_inst_new(IrCmd::BUFFER_READI32, &[]);
    inst1.last_use = 2;
    function.instructions.push(inst1);

    let mut regs = IrRegAllocX64::ir_reg_alloc_x_64_ir_reg_alloc_x_64(
        &mut build,
        &mut function,
        core::ptr::null_mut(),
    );

    function.instructions[0].reg_x64 = regs.take_reg(RegisterX64::eax, 0);
    let inst0_ptr = &mut function.instructions[0] as *mut IrInst;
    unsafe { regs.preserve(&mut *inst0_ptr) };

    function.record_restore_location(
        0,
        ValueRestoreLocation {
            op: IrOp::ir_op_ir_op_kind_u32(IrOpKind::VmReg, 16),
            kind: IrValueKind::Double,
            conversion_cmd: IrCmd::UINT_TO_NUM,
            lazy: false,
        },
    );

    function.instructions[1].reg_x64 = regs.take_reg(RegisterX64::eax, 1);
    let inst0_ptr = &mut function.instructions[0] as *mut IrInst;
    unsafe { regs.restore(&mut *inst0_ptr, true) };

    assert_eq!(function.instructions[0].reg_x64, RegisterX64::eax);
    // Must reload via integer `mov eax, dword ptr [rsp+...]` (NOT `vcvttsd2si`).
    assert!(
        !build.text.contains("vcvttsd2si"),
        "stack-spilled Int was wrongly converted as Double:\n{}",
        build.text
    );
    assert!(
        build.text.contains("mov         eax,dword ptr [rsp+048h]"),
        "expected integer stack-spill reload:\n{}",
        build.text
    );
}

#[test]
fn all_134_luau_f_table_builtins_wired_and_correct() {
    let missing_ptr = luau_f_missing as usize;
    let mut wired = 0usize;
    for id in 1..=(LBF::LBF_TABLE_CLEAR as usize) {
        let entry = luauF_table[id].expect("luauF_table entry must be Some");
        assert_ne!(
            entry as usize, missing_ptr,
            "LBF id {id} is still wired to luau_f_missing"
        );
        wired += 1;
    }
    assert_eq!(wired, 134, "expected all 134 non-LBF_NONE builtins wired");

    let script = r##"
-- bit32.arshift with negative/sign-bit values (regression for i32->f64 cast)
assert(bit32.arshift(0x80000000, 1) == 0xC0000000)
assert(bit32.arshift(0x80000000, 31) == 0xFFFFFFFF)
assert(bit32.arshift(0x7FFFFFFF, 1) == 0x3FFFFFFF)

-- table.find rawfind array fast path & table.clear
local arr = {10, 20, "hi", vector.create(1, 2, 3), 0/0, 50}
assert(table.find(arr, 10) == 1)
assert(table.find(arr, "hi") == 3)
assert(table.find(arr, vector.create(1, 2, 3)) == 4)
assert(table.find(arr, 50, 4) == 6)
assert(table.find(arr, 10, 2) == nil)
assert(table.find(arr, 0/0) == nil)
table.clear(arr)
assert(#arr == 0 and arr[1] == nil)

-- buffer fastcalls + STORE_TAG restore-location preservation regression
local function buf_reuse(zero)
    local b2 = buffer.create(2)
    buffer.writei8(b2, zero + 0, 11)
    buffer.writeu8(b2, zero + 1, 22)
    buffer.writei16(b2, zero + 0, 0x1234)
    assert(buffer.readi16(b2, zero + 0) == 0x1234)
    buffer.writeu16(b2, zero + 0, 0xABCD)
    assert(buffer.readu16(b2, zero + 0) == 0xABCD)
    local b8 = buffer.create(8)
    buffer.writef32(b8, zero + 0, 1.5)
    assert(buffer.readf32(b8, zero + 0) == 1.5)
    buffer.writef64(b8, zero + 0, 3.25)
    assert(buffer.readf64(b8, zero + 0) == 3.25)
end
buf_reuse(0)

-- select & table.unpack & vector library
local function sel(...)
    return select("#", ...), select(2, ...)
end
local cnt, s2, s3 = sel("a", "b", "c")
assert(cnt == 3 and s2 == "b" and s3 == "c")
local u1, u2, u3 = table.unpack({7, 8, 9})
assert(u1 == 7 and u2 == 8 and u3 == 9)
local v = vector.normalize(vector.create(3, 4, 0))
assert(math.abs(vector.magnitude(v) - 1) < 1e-6)
assert(vector.dot(vector.create(1, 2, 3), vector.create(4, 5, 6)) == 32)

return "OK"
"##;

    run_both_modes("builtins_134_and_regalloc", script);
}
