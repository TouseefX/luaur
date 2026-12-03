# Open bugs found but not yet fixed

Recorded so the diagnosis is not repeated. Both were found while porting
release/745 and are **pre-existing on `b2e46717`** — neither is caused by the
745 work.

## 1. Codegen const-prop: `INT_MAX` sentinel produces a bogus array address

**Symptom.** `tests/conformance/attrib.luau` panics in a debug build at
`const_prop_state_get_combined_array_load_offset_op.rs`:

```
attempt to multiply with overflow
```

Triggered by `a[-2^31] = 12` (line 92 of `attrib.luau`).

This is **live in CI**: `Test — ubuntu-latest` fails with

```
attempt to multiply with overflow
thread 'tests::conformance_attrib::conformance_attrib' panicked at
  crates/luaur-code-gen/src/methods/const_prop_state_get_combined_array_load_offset_op.rs:24:37
FAIL [0.063s] (311/5718) luaur-conformance tests::conformance_attrib::conformance_attrib
```

Note it is a *debug-build* arithmetic check (`attempt to multiply with
overflow` is inserted by `debug-assertions`, and `cargo nextest` in CI runs
the debug profile). It is also reproducible directly with a throwaway
`[[test]]` that sets `CODEGEN = true` before calling `runConformance`, which
is how the trace below was obtained.

**Root cause, traced end to end.**

1. `translate_inst_set_table` / `translate_inst_get_table` mirror upstream and
   emit `TRY_NUM_TO_INDEX` → `SUB_INT(index, 1)` → `CHECK_ARRAY_SIZE`.
2. `TRY_NUM_TO_INDEX` lowers to `vcvttsd2si`, whose out-of-range/NaN result is
   the sentinel `0x80000000` (`INT_MIN`) — correct, because upstream relies on
   the *size check* to reject it.
3. For a table **write**, `SUB_INT` of 1 against that direct result wraps:
   `INT_MIN - 1 == INT_MAX`. Const-prop then sees a *positive* bound that looks
   in-range, and folds `INT_MAX * sizeof(TValue)`.
4. C++ never sees this: signed overflow is UB there and evaluates saturated on
   the reference build, and its assertions (`CODEGEN_ASSERT(loadOffset == 0)`,
   `intOp(writeOffsetOp) == 0`) are compiled out in release so it silently
   proceeds down a path the port asserts on.

**Partial fix that was tried and reverted.** Guarding the constant-offset fold
with a range check (`0..=i32::MAX / sizeof(TValue)`) in both
`getCombinedArrayLoadOffsetOp` and `forwardTableStoreToLoad` removes the
overflow, but then the *next* invariant breaks: `OPT_OP_D` on a 3-operand
`STORE_TVALUE` yields `kind == None`, which the port's `CODEGEN_ASSERT`
rejects. Making those paths tolerant got as far as compiling and running, then
hit unbounded recursion inside const-prop and a stack overflow — strictly
worse than the clean panic. Reverted; the tree is back to the panic.

**Two further experiments, both reverted.**

*Guard the fold by range* (`0..=i32::MAX / sizeof(TValue)` in both
`getCombinedArrayLoadOffsetOp` and `forwardTableStoreToLoad`): removes the
overflow, but the next invariant breaks — `OPT_OP_D` on a 3-operand
`STORE_TVALUE` yields `kind == None`, which `forwardTableStoreToLoad`'s
`CODEGEN_ASSERT(intOp(writeOffsetOp) == 0)` rejects. Tolerating that compiles
and runs, then hits unbounded recursion inside const-prop.

*`wrapping_mul`* (matching the reference release build's two's-complement
wrap, since C++ does the same `int * sizeof(TValue)`): removes the debug
overflow cleanly with no control-flow change, and the CI annotation disappears.
But the test then failed differently: a stack overflow. **That result was
misattributed.** Further bisection (bug 3) showed the stack overflow happens on
a *pristine* tree too, with codegen forced **off**, for any script that prints
a true boolean — so it was the harness failing, not the multiply. In other
words `wrapping_mul` very likely *does* fix this bug, and the next thing in
line was an unrelated pre-existing failure. It still needs re-verifying once
bug 3 is fixed, and it is still worth pinning down what upstream's release
build actually computes rather than assuming a two's-complement wrap.

**What a correct fix needs.** Decide, against upstream semantics, what
`forwardTableStoreToLoad`/`invalidateTableStoreLocation` should do when
`writeOffsetOp.kind() == None` (upstream only reaches there with a constant
because of an invariant the port does not yet maintain), and make the
`GET_SLOT_NODE_ADDR`/`GET_ARR_ADDR` cache bookkeeping consistent with it.
This wants a runnable C++ oracle with assertions enabled
(`make config=debug` + `--codegen`) to compare IR dumps, which the reference
build here does not provide.

## 2. `conformance_attrib` hangs in release builds

Separately from (1): with no codegen enabled, `conformance_attrib` **never
finishes** in a `--profile hyper` (release) build — it is still running after
60 s and is the only test that does this. Debug builds panic in codegen
instead (bug 1). The pristine tree at `b2e46717` behaves identically, so this
predates the 745 work.

Also pre-existing: several conformance tests (`conformance_basic`,
`conformance_bitwise`, …) stack-overflow when run in a **debug** build on a
2-core/3 GB sandbox. They pass in CI, which suggests the debug frames are
simply too large for the default 2 MB test-thread stack on this box; do not
read that as a regression.

## 3. A64 instruction lowering aborts on a trivial function (every conformance test, every target)

**This is the `conformance_attrib` failure.** It is the only real bug in the
chain; everything earlier suspected (codegen const-prop, the VM, the compiler,
`wrapping_mul`) was a red herring produced by mis-reading a *harness contract
violation* of mine as a program bug. See "How it was mis-diagnosed" below so it
is not repeated.

### The bug

`getAssembly(target = A64)` on x86_64 aborts while lowering. Reproduced with
the smallest possible program:

```lua
print(true)
return ('OK')
```

Minimising from `attrib.luau` (106 lines) landed on `print((nil or 5) == 5)`,
then `print(5 == 5)`, then `print(true)` — the shape only matters insofar as it
produces the lowering sequence below.

**Ruled out by measurement, in this order:**

| Hypothesis | How it was killed |
| --- | --- |
| Compiler miscompiles constants | `luaur-compile text` bytecode for `print(5 == 5)` is *identical* to C++ `luau-compile`: `GETIMPORT / LOADB R1 1 / CALL` |
| VM executes `LOADB`/`JUMPIFEQ` wrongly | `run_luau` prints `true` correctly; C++ agrees interpreted and `--codegen` |
| Codegen const-prop `wrapping_mul` | Fails identically with codegen forced **off**, and on a pristine tree |
| Harness `print`/`lua_silence` plumbing | With A64 lowering skipped, `print(true)` **passes** and `SILENCE CALLED` is reached |
| `index2addr` negative-index arithmetic | Prints slots, matches C++ `L->top + idx` exactly on all real calls |

**Narrowed to:** `lower_function_a_64` → final phase
`lower_ir_a_64_...` → `IrLoweringA64::ir_lowering_a_64_lower_inst`.

Phases `kill_unused_blocks`, `compute_cfg_info`,
`const_prop_in_block_chains`, `mark_dead_stores`,
`compute_cfg_block_edges`, `get_sorted_block_order` and
`update_last_use_locations` all complete. The function being lowered is
**1 block, 12 instructions**. Instruction lowering reaches
`idx=3 cmd=STORE_INT` and then aborts.

**Reached by the current run:** `STORE_INT` (which is textually faithful to
C++ `case IrCmd::STORE_INT`), `temp_addr`, `temp_int`, `reg_op`, `str`,
`place_a`, `place`, `commit`, `extend`, and the `AssemblyBuilderA64`
constructor. `place_a`'s `reg`/`imm`/`pre`/`post` encoding is *identical* to
745's `AssemblyBuilderA64::placeA` (verified line by line against
`release/745`, which differs from master here — check 745, not master, when
comparing assembler code).

**Also verified:** `place` never writes outside `code[..]` (explicit bounds
probe, no hit); the only `Vec::resize` on `code` is in `extend`, which
re-derives `code_pos`/`code_end` from the vector data pointer immediately.
That reallocation pattern is still fragile and worth converting to indices,
but it is not this abort.

**Next step:** the abort is a nested `assert!`, and `LUAU_DEBUGBREAK!` raises
`SIGTRAP` so no Rust backtrace is available. Instrument by *adding*
`eprintln!` at the head of each remaining callee in `lower_inst`'s
`STORE_INT` path rather than by depth guards — three separate depth guards
(`reg_op`, `lower_inst`, `translate_inst`) all stayed cold, and a
`backtrace::force_capture` inside the failing frame did not print, which is
itself a clue that the abort happens **outside** the frame the guards were
placed in.

### How it was mis-diagnosed (do not repeat)

The conformance harness contract is: **a test must `return 'OK'`.** My first
minimal reproducers (`print(true)`, `print(1==1)`) omitted it, so after the
script succeeded the harness called `lua_isstring(L, -1)` on an *empty* stack
and hit `api_check` in `index2addr`. That is my test's fault; C++'s
`Conformance.test.cpp` has exactly the same `REQUIRE(lua_isstring(L, -1))`
and would fail the same way. Three turns were spent treating that assert as
the bug. Always append `return ('OK')`.

A second false trail: `output_binary` is `false` in the port's harness and
`true` upstream. It makes no observable difference here (both still abort) and
was left alone; it should still be aligned to upstream eventually.

Consequence worth stating plainly: **`luau_codegen_supported()` returning
`false` was masking this.** The pass was dead code on x86_64 before `b2e46717`.
Also note `getAssembly(A64)` on x86_64 is an *upstream-supported* path — test
suite "lowering on both platforms" — so making it work is required, not
optional.
